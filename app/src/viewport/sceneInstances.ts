import { mainOnly } from './sceneLod'
import { InstancedBufferAttribute, InstancedMesh, Matrix4, Vector3, type Object3D } from 'three'
import { publishBatch } from './instanceUpdates'
import type { LightingQuality } from '@/store/preferences'
import type { StreetVisibility } from './streetVisibility'
import { parkedSpec, type ParkedVehicles, type ParkingSpace } from './parkedVehicles'

// A single EXT_mesh_gpu_instancing node may span the entire city. Frustum
// culling its aggregate sphere then submits every parked car to every
// cascade. Keep the glTF matrices as the authority and compact two lists:
// nearby casters and visible distant copies sharing the same geometry.
export function staticInstances(root: Object3D) {
    if (root.userData.movaraStaticInstances !== true) return
    const sources: InstancedMesh[] = []
    // glTF multi-material primitives share one parent node and one set of
    // transforms. Replace the glass, signs and body together, exactly once.
    const spaces: ParkingSpace[] = []
    const rows = new Map<Object3D, ParkingSpace[]>()
    function owner(mesh: InstancedMesh) {
        return mesh.userData.movaraParked ? mesh : mesh.parent!
    }
    function detailSize(mesh: Object3D) {
        for (let node: Object3D | null = mesh; node; node = node.parent) {
            const size: unknown = node.userData.movaraDetail
            if (typeof size === 'number' && Number.isFinite(size) && size > 0) return size
        }
        return 0
    }
    root.updateWorldMatrix(true, true)
    root.traverse((mesh) => {
        if (
            mesh instanceof InstancedMesh &&
            mesh.parent &&
            mesh.visible &&
            (mesh.count >= 8 || detailSize(mesh) > 0 || parkedSpec(owner(mesh).userData.movaraParked)) &&
            !mesh.instanceColor &&
            !mesh.morphTexture &&
            mesh.children.length === 0 &&
            !Object.values(mesh.geometry.attributes).some(
                (a) => a instanceof InstancedBufferAttribute,
            )
        )
            sources.push(mesh)
    })
    if (!sources.length) return
    const matrix = new Matrix4()
    const batches = sources.map((near) => {
        const feature = detailSize(near)
        if (feature) {
            near.layers.set(mainOnly)
            near.castShadow = false
        }
        // Only casters need a shadow-free copy. Detail meshes and unlit
        // parts already render in one pass, even when the camera is far.
        const far = near.castShadow ? near.clone(false) : undefined
        if (far) {
            near.parent!.add(far)
            far.name = near.name + ' (distant)'
            far.castShadow = false
            far.count = 0
        }
        const original = near.instanceMatrix.array.slice()
        const node = owner(near)
        const spec = parkedSpec(node.userData.movaraParked)
        if (spec && !rows.has(node)) {
            const row = Array.from({ length: near.count }, (_, i) => {
                const transform = new Matrix4()
                near.getMatrixAt(i, transform)
                transform.premultiply(near.matrixWorld)
                const position = new Vector3().setFromMatrixPosition(transform)
                return {
                    spec,
                    id: spaces.length + i,
                    position,
                    transform,
                    upgraded: false,
                    score: 0,
                }
            })
            rows.set(node, row)
            spaces.push(...row)
        }
        const g = near.geometry
        if (!g.boundingSphere) g.computeBoundingSphere()
        const spheres = Array.from({ length: near.count }, (_, i) => {
            near.getMatrixAt(i, matrix)
            return g.boundingSphere!.clone().applyMatrix4(matrix.premultiply(near.matrixWorld))
        })
        const assignment = new Int8Array(near.count).fill(-1)
        return { original, near, far, feature, spheres, assignment, bays: rows.get(node) }
    })
    function upload(mesh: InstancedMesh, count: number) {
        mesh.count = count
        mesh.visible = count > 0
        publishBatch(mesh)
    }
    let revision = -1
    let lastReach = -1
    let lastParking: ParkedVehicles | undefined
    return (views: StreetVisibility, quality: LightingQuality, parking?: ParkedVehicles) => {
        if (lastParking && lastParking !== parking) lastParking.group.visible = false
        if (parking) parking.group.visible = true
        const replaced = parking?.update(spaces, views, quality)
        const reach =
            quality === 'performance'
                ? 0
                : quality === 'balanced'
                  ? 112
                  : Math.min(1200, Math.max(quality === 'ultra' ? 310 : 235, views.eye.y * 1.85))
        if (
            !replaced &&
            revision === views.revision &&
            reach === lastReach &&
            lastParking === parking
        )
            return
        lastParking = parking
        revision = views.revision
        lastReach = reach
        for (const { near, far, original, feature, spheres, assignment, bays } of batches) {
            let changed = false
            for (let i = 0; i < spheres.length; i++) {
                const sphere = spheres[i]
                const d = sphere.center.distanceToSquared(views.eye)
                // Leave an apron for shadows entering the view from the
                // sides. The rear-view cameras share the main frame buffers.
                const pad = 15 + 14 * sphere.radius
                const caster = near.castShadow && reach > 0 && d <= (reach + pad) ** 2
                const visible =
                    !(parking && bays?.[i]?.upgraded) &&
                    (feature
                        ? views.inFront(sphere.center, sphere.radius + 2) &&
                          views.detail(sphere, feature, assignment[i] > 0)
                        : views.sees(sphere.center, sphere.radius + (caster ? pad : 6)))
                const target = visible ? (caster || !far ? 1 : 2) : 0
                if (assignment[i] !== target) {
                    assignment[i] = target
                    changed = true
                }
            }
            if (!changed) continue
            let n = 0,
                f = 0
            for (let i = 0; i < assignment.length; i++) {
                if (!assignment[i]) continue
                const row = original.subarray(i * 16, i * 16 + 16)
                if (assignment[i] === 2 && far) far.instanceMatrix.array.set(row, f++ * 16)
                else near.instanceMatrix.array.set(row, n++ * 16)
            }
            upload(near, n)
            if (far) upload(far, f)
        }
    }
}
