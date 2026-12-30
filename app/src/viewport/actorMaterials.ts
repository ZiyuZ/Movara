import { variantFor as hash, walkerIndex } from './vehicleIdentity'
import { fitPanelFont } from './panelText'
import { walkers, workshopLivery, workshopModels } from '@/lib/streetFiles'
import {
    CanvasTexture,
    Color,
    Mesh,
    type Material,
    MeshPhysicalMaterial,
    MeshStandardMaterial,
    type Object3D,
    type Texture,
    SRGBColorSpace,
} from 'three'
import { MeshStandardNodeMaterial } from 'three/webgpu'
import { luminance, materialColor, mix, smoothstep, texture, uniform, uv } from 'three/tsl'

import { finishes } from '@/store/actorAssets'
import type { EntitySnapshot } from '@/generated'

const paints = finishes.map(([, color]) => color)
const carPaints = paints.map((color) => new Color(color))
export const deliveryYellow = new Color('#e5a326')
export const sharedBlue = new Color('#1fa5cb')
const frames = [...carPaints, sharedBlue]
const frameIndex = (e: EntitySnapshot) =>
    e.rider?.kind === 'SharedBike' ? paints.length : (e.id + 1) % paints.length

export const frameColor = (e: EntitySnapshot) => frames[frameIndex(e)]
const liveries = new Map(
    workshopModels.map((key) => {
        const hex = workshopLivery[key]
        return [key, hex ? new Color(hex) : undefined] as const
    }),
)
export const carColor = (e: EntitySnapshot, paint?: number) =>
    (e.vehicle_model && liveries.get(e.vehicle_model)) ?? carPaints[paint ?? hash(e.id) % paints.length]

// Textured CARLA paint keeps the original finish in slot zero.
export function fleetColor(e: EntitySnapshot, paint?: number, factory?: Color) {
    if (!factory) return carColor(e, e.kind === 'EgoVehicle' ? paint : undefined)
    const i = e.kind === 'EgoVehicle' ? 0 : hash(e.id) % (paints.length + 1)
    return i ? carPaints[i - 1] : factory
}

const fabrics = ['#ffffff', '#7faad8', '#fcb38a', '#7ec3b3', '#e991a9', '#aaa5d6', '#bac4d0']
const brightness = (c: Color) => 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b
const dyes = fabrics.map((hex, i) => {
    const color = new Color(hex)
    // Keep folds and stitching visible on dark coats. The first option retains the atlas.
    return color.multiplyScalar((i === 0 ? 1 : 1.25) / brightness(color))
})
// The distant silhouette uses the dominant coat colour from each bundled atlas.
const coats = walkers.map(([, base]) =>
    dyes.map((dye, i) => {
        const color = new Color(base)
        return i === 0 ? color : color.lerp(dye.clone().multiplyScalar(brightness(color)), 0.85)
    }),
)
export const coatColor = (id: number) => coats[walkerIndex(id, coats.length)][hash(id) % fabrics.length]

// Recolour frame enamel while retaining shading and decals.
function cycleMaterials(mat: MeshStandardMaterial) {
    const { r, g, b } = materialColor
    const mask = smoothstep(0.006, 0.023, g.sub(r.max(b)))
    const shading = g.mul(12).min(1.4)
    return frames.map((color) => {
        const finish = new MeshStandardNodeMaterial({
            map: mat.map,
            normalMap: mat.normalMap,
            roughnessMap: mat.roughnessMap,
            metalnessMap: mat.metalnessMap,
            aoMap: mat.aoMap,
            roughness: mat.roughness,
            side: mat.side,
            metalness: mat.metalness,
        })
        finish.colorNode = mix(materialColor.rgb, uniform(color).mul(shading), mask)
        return finish
    })
}

// Keep texture ownership on the original template. Each finish is shared
// across its instances and keeps the original UVs, AO and normal maps.
export class ActorMaterials {
    private variants = new Map<MeshStandardMaterial, Material[]>()
    private plates: Texture[] = []
    private signs = new Map<MeshStandardMaterial, Map<string, MeshStandardMaterial>>()

    /** One emissive texture per service, shared by front, side and rear signs. */
    private destination(mat: MeshStandardMaterial, text: string) {
        let signs = this.signs.get(mat)
        if (!signs) this.signs.set(mat, (signs = new Map()))
        const ready = signs.get(text)
        if (ready) return ready
        const el = document.createElement('canvas')
        el.width = 512
        el.height = 67
        const ctx = el.getContext('2d')
        if (!ctx) return mat
        ctx.fillStyle = '#101519'
        ctx.fillRect(0, 0, el.width, el.height)
        ctx.fillStyle = '#ffbf52'
        fitPanelFont(ctx, text, 54, 494, '"Microsoft YaHei", "Noto Sans CJK SC", sans-serif', 700)
        ctx.textAlign = 'center'
        ctx.textBaseline = 'middle'
        ctx.fillText(text, el.width / 2, el.height / 2)
        const screen = mat.clone()
        const texture = new CanvasTexture(el)
        texture.flipY = false
        texture.colorSpace = SRGBColorSpace
        screen.map = screen.emissiveMap = texture
        signs.set(text, screen)
        return screen
    }

    prepare(mesh: Mesh, human: boolean, vehicle: boolean) {
        const mat = mesh.material
        if (!(mat instanceof MeshStandardMaterial) || this.variants.has(mat)) return
        const rows = mat.userData.movaraRows
        if (mat.name === 'Plate' && mat.map && Number.isInteger(rows) && rows > 1 && rows <= 32) {
            const source = mat.map
            this.variants.set(mat, Array.from({ length: rows }, (_, index) => {
                const plate = mat.clone()
                const map = source.clone()
                map.offset.y = index / rows
                plate.map = plate.emissiveMap = map
                this.plates.push(map)
                return plate
            }))
            return
        }
        if (mat.name === 'city-bicycle_body1') {
            this.variants.set(mat, cycleMaterials(mat))
            return
        }
        if (human) {
            if (/Eye_/.test(mat.name)) mat.roughness = 0.16
            if (/Hair/.test(mat.name)) mat.roughness = Math.max(mat.roughness, 0.52)
            // Only tint the jacket quadrant, preserving hair alpha and skin tone.
            if (mat.name === 'Gen2' && mat.map) {
                const albedo = texture(mat.map)
                const jacket = uv().x.greaterThan(0.5).and(uv().y.lessThan(0.5))
                this.variants.set(
                    mat,
                    dyes.map((dye, i) => {
                        const cloth = new MeshStandardNodeMaterial({
                            map: mat.map,
                            normalMap: mat.normalMap,
                            roughnessMap: mat.roughnessMap,
                            aoMap: mat.aoMap,
                            aoMapIntensity: mat.aoMapIntensity,
                            normalScale: mat.normalScale,
                            alphaTest: mat.alphaTest,
                            roughness: mat.roughness,
                            side: mat.side,
                            metalness: 0,
                        })
                        cloth.opacityNode = albedo.a
                        const fabric = mix(
                            albedo.rgb,
                            luminance(albedo.rgb).mul(uniform(dye).rgb),
                            uniform(i ? 0.85 : 0),
                        )
                        cloth.colorNode = jacket.select(fabric, albedo.rgb)
                        return cloth
                    }),
                )
            } else if (/_(Shirt|Jacket|Dress)/.test(mat.name)) {
                this.variants.set(
                    mat,
                    fabrics.map((tint) => {
                        const cloth = mat.clone()
                        cloth.color.multiply(new Color(tint))
                        cloth.metalness = 0
                        return cloth
                    }),
                )
            }
        }
        if (!vehicle || !/^(paint$|MI_CarPaint|MI_.*_CarExterior)/.test(mat.name)) return
        // An entire body atlas can include glass, rubber and lights.
        // Only solid paint panels may be recoloured.
        const colours = /CarExterior/.test(mat.name)
            ? [null]
            : mat.map && mat.name !== 'paint'
              ? [null, ...paints]
              : paints
        this.variants.set(
            mat,
            colours.map((color) => {
                const coat = new MeshPhysicalMaterial({
                    map: mat.map,
                    normalMap: mat.normalMap,
                    roughnessMap: mat.roughnessMap,
                    aoMap: mat.aoMap,
                    metalnessMap: mat.metalnessMap,
                    color: mat.color,
                    roughness: mat.roughness,
                    metalness: mat.metalness,
                    side: mat.side,
                    clearcoat: 0.83,
                    clearcoatRoughness: 0.145,
                })
                if (color) {
                    if (mat.name !== 'paint') coat.map = null
                    // Pearl finishes scatter light through the colour coat.
                    // Retain the sharper dielectric reflection above it.
                    const pearl = color === '#e6e5df' || color === '#b3a698'
                    coat.metalness = pearl ? 0.25 : 0.48
                    coat.roughness = pearl ? 0.34 : 0.27
                    coat.clearcoat = 1
                    coat.clearcoatRoughness = pearl ? 0.145 : 0.105
                    coat.color.set(color)
                }
                return coat
            }),
        )
    }

    parked(mat: MeshStandardMaterial, sign?: string, space = 0) {
        if (mat.name === 'Route' && sign) return this.destination(mat, sign)
        const plates = mat.name === 'Plate' && this.variants.get(mat)
        const plate = plates && plates[space % plates.length]
        return plate instanceof MeshStandardMaterial ? plate : mat
    }

    apply(body: Object3D, entity: EntitySnapshot) {
        if (!this.variants.size && !entity.headsign) return
        const factory = entity.kind === 'EgoVehicle'
        const painted: [Mesh, Material[]][] = []
        body.traverse((o) => {
            if (!(o instanceof Mesh)) return
            if (entity.headsign && o.material.name === 'Route' && o.material instanceof MeshStandardMaterial) {
                o.material = this.destination(o.material, entity.headsign)
                return
            }
            const options = this.variants.get(o.material)
            if (!options) return
            const original = hash(entity.id) % options.length
            if (o.material.name === 'city-bicycle_body1') {
                o.material = options[frameIndex(entity)]
            } else if (o.material.name === 'Plate') {
                o.material = options[original]
            } else if (o.material.name === 'paint') {
                painted.push([o, options])
            } else {
                o.material = options[factory && o.material.map ? 0 : original]
            }
        })
        if (!painted.length) return
        let current = -1
        return (index = hash(entity.id) % painted[0][1].length) => {
            if (current === index) return
            current = index
            for (const [mesh, options] of painted) mesh.material = options[index] ?? options[0]
        }
    }

    dispose() {
        for (const signs of this.signs.values()) {
            for (const mat of signs.values()) {
                mat.map?.dispose()
                mat.dispose()
            }
        }
        this.signs.clear()
        this.plates.forEach((map) => map.dispose())
        this.plates = []
        for (const options of this.variants.values()) for (const m of options) m.dispose()
        this.variants.clear()
    }
}
