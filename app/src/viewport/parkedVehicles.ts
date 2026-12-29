import {
    BufferGeometry,
    Color,
    Group,
    InstancedMesh,
    Matrix4,
    Mesh,
    MeshBasicMaterial,
    MeshStandardMaterial,
    Vector3,
} from 'three'
import { mergeGeometries } from 'three/addons/utils/BufferGeometryUtils.js'
import { ContactShade } from './ContactShade'
import { publishBatch } from './instanceUpdates'
import { workshopCars } from '@/lib/streetFiles'
import type { LightingQuality } from '@/store/preferences'
import type { StreetVisibility } from './streetVisibility'

export type ParkedSpec = {
    model: string
    color: string
    headsign?: string
}

export function parkedSpec(node: unknown): ParkedSpec | undefined {
    if (!node || typeof node !== 'object') return
    const spec = node as ParkedSpec
    if (
        typeof spec.model !== 'string' ||
        !workshopCars.has('assets/vehicles/' + spec.model + '.glb')
    )
        return
    if (typeof spec.color !== 'string' || !/^#[0-9a-f]{6}$/i.test(spec.color)) return
    if (
        spec.headsign !== undefined &&
        (typeof spec.headsign !== 'string' || spec.headsign.length > 80)
    )
        return
    return spec
}

export interface ParkingSpace {
    id: number
    spec: ParkedSpec
    transform: Matrix4
    position: Vector3
    upgraded: boolean
    score: number
}

interface Template {
    scene: Group
    materials: {
        parked: (mat: MeshStandardMaterial, sign?: string, id?: number) => MeshStandardMaterial
    }
}

const capacity = 16
type Panel = InstancedMesh<BufferGeometry, MeshStandardMaterial>

interface Part {
    geometry: BufferGeometry
    surface: MeshStandardMaterial
    finishes: Map<MeshStandardMaterial, Panel>
}

// Bake a rigid bind pose once per model. Reuse the geometry even across
// different headsigns and plate numbers. ModelLibrary owns the materials.
function assembly(source: Template) {
    const parts = new Map<MeshStandardMaterial, BufferGeometry[]>()
    source.scene.updateMatrixWorld(true)
    source.scene.traverseVisible((o) => {
        if (!(o instanceof Mesh) || !(o.material instanceof MeshStandardMaterial)) return
        if (o.name === 'MovaraDriver') return
        let list = parts.get(o.material)
        if (!list) parts.set(o.material, (list = []))
        list.push(o.geometry.clone().applyMatrix4(o.matrixWorld))
    })
    const layers: Part[] = []
    for (const [surface, shapes] of parts) {
        const geometry = shapes.length === 1 ? shapes[0] : mergeGeometries(shapes)
        if (geometry && shapes.length !== 1) shapes.forEach((g) => g.dispose())
        for (const part of geometry ? [geometry] : shapes)
            layers.push({ geometry: part, surface, finishes: new Map() })
    }
    return layers
}

type Resolve = (model: string, close: boolean) => Template | undefined

export class ParkedVehicles {
    readonly group = new Group()
    private models = new Map<Group, Part[]>()
    private layers: InstancedMesh[] = []
    private footprint = new Matrix4()
    private shade = new InstancedMesh(
        new ContactShade(),
        new MeshBasicMaterial({
            color: '#06090d',
            vertexColors: true,
            transparent: true,
            depthWrite: false,
        }),
        capacity,
    )
    private slots: ParkingSpace[] = []
    private tint = new Color()
    private previous?: ParkingSpace[]
    private previousQuality?: LightingQuality
    private revision = -1
    private generation = -1
    private pending = false

    constructor(
        private resolve: Resolve,
        private loaded: () => number,
    ) {
        this.shade.count = 0
        this.shade.visible = false
        this.shade.raycast = () => {}
        this.group.add(this.shade)
        this.layers.push(this.shade)
    }

    // Only the nearest parked cars use a higher level. Keep the static
    // car visible until every part of the replacement is actually ready.
    update(spaces: ParkingSpace[], views: StreetVisibility, quality: LightingQuality) {
        const generation = this.loaded()
        if (
            this.previous === spaces &&
            this.previousQuality === quality &&
            this.revision === views.revision &&
            this.generation === generation &&
            !this.pending
        )
            return false
        this.previous = spaces
        this.previousQuality = quality
        this.revision = views.revision
        this.generation = generation
        this.pending = false
        const max =
            quality === 'performance'
                ? 3
                : quality === 'balanced'
                  ? 7
                  : quality === 'high'
                    ? 11
                    : capacity
        const reach = quality === 'performance' ? 19 : quality === 'balanced' ? 42 : 70
        const [detailCount, detailReach] = {
            performance: [0, 0], balanced: [2, 24], high: [4, 38], ultra: [6, 52],
        }[quality]
        for (const layer of this.layers) layer.count = 0
        this.slots.length = 0
        for (const space of spaces) {
            const d = space.position.distanceToSquared(views.eye)
            space.score = d * (space.upgraded ? 0.72 : 1)
            space.upgraded = false
            if (space.score > reach ** 2 || !views.inFront(space.position, 5.5)) continue
            this.slots.push(space)
        }
        this.slots.sort((a, b) => a.score - b.score)
        let built = false
        for (let i = 0; i < Math.min(max, this.slots.length); i++) {
            const space = this.slots[i]
            const { model, color, headsign } = space.spec
            const close = i < detailCount && space.score < detailReach ** 2
            const template = this.resolve(model, close)
            if (!template) continue
            let parts = this.models.get(template.scene)
            if (!parts) {
                if (built) {
                    this.pending = true
                    continue
                }
                built = true
                parts = assembly(template)
                this.models.set(template.scene, parts)
            }
            if (!parts.length) continue
            this.tint.set(color)
            for (const { geometry, surface, finishes } of parts) {
                const mat = template.materials.parked(surface, headsign, space.id)
                let layer = finishes.get(mat)
                if (!layer) {
                    layer = new InstancedMesh(geometry, mat, capacity)
                    layer.name = 'Parked ' + model + ' ' + mat.name
                    layer.castShadow = !mat.transparent && mat.name !== 'Plate'
                    layer.receiveShadow = true
                    layer.count = 0
                    finishes.set(mat, layer)
                    this.layers.push(layer)
                    this.group.add(layer)
                }
                if (surface.name === 'paint') layer.setColorAt(layer.count, this.tint)
                layer.setMatrixAt(layer.count++, space.transform)
            }
            const { length, width } = template.scene.userData.movaraVehicle
            this.footprint.makeScale(length + 0.94, 1, width + 0.83).setPosition(0, 0.018, 0)
            this.shade.setMatrixAt(this.shade.count++, this.footprint.premultiply(space.transform))
            space.upgraded = true
        }
        for (const layer of this.layers) {
            layer.visible = !!layer.count
            if (!layer.count) continue
            publishBatch(layer)
        }
        return true
    }
    dispose() {
        this.group.clear()
        for (const parts of this.models.values()) for (const part of parts) part.geometry.dispose()
        for (const layer of this.layers) layer.dispose()
        this.shade.geometry.dispose()
        this.shade.material.dispose()
        this.layers.length = 0
        this.models.clear()
    }
}
