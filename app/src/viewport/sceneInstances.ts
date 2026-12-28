import {
    type Camera,
    DynamicDrawUsage,
    Frustum,
    InstancedBufferAttribute,
    InstancedMesh,
    Matrix4,
    type Object3D,
    Sphere,
} from 'three'
import type { LightingQuality } from '@/store/preferences'

// A single EXT_mesh_gpu_instancing node may span the entire city. Frustum
// culling its aggregate sphere then submits every parked car to every
// cascade. Keep the glTF matrices as the authority and compact two lists:
// nearby casters and visible distant copies sharing the same geometry.
export function staticInstances(root: Object3D) {
    if (root.userData.movaraStaticInstances !== true) return
    const sources: InstancedMesh[] = []
    root.updateWorldMatrix(true, true)
    root.traverse((mesh) => {
        if (
            mesh instanceof InstancedMesh &&
            mesh.parent &&
            mesh.visible &&
            mesh.count >= 8 &&
            !mesh.instanceColor &&
            !mesh.morphTexture &&
            mesh.children.length === 0 &&
            !Object.values(mesh.geometry.attributes).some((a) => a instanceof InstancedBufferAttribute)
        )
            sources.push(mesh)
    })
    if (!sources.length) return
    const matrix = new Matrix4()
    const bounds = new Sphere()
    const frustum = new Frustum()
    const batches = sources.map((near) => {
        const far = near.clone(false)
        near.parent!.add(far)
        far.name = near.name + ' (distant)'
        far.castShadow = false
        far.count = 0
        near.instanceMatrix.setUsage(DynamicDrawUsage)
        far.instanceMatrix.setUsage(DynamicDrawUsage)
        const original = near.instanceMatrix.array.slice()
        const g = near.geometry
        if (!g.boundingSphere) g.computeBoundingSphere()
        const spheres = Array.from({ length: near.count }, (_, i) => {
            near.getMatrixAt(i, matrix)
            return g.boundingSphere!.clone().applyMatrix4(matrix.premultiply(near.matrixWorld))
        })
        const assignment = new Int8Array(near.count).fill(-1)
        return { original, near, far, spheres, assignment }
    })
    function upload(mesh: InstancedMesh, count: number) {
        mesh.count = count
        mesh.visible = count > 0
        mesh.boundingSphere = null
        mesh.boundingBox = null
        mesh.instanceMatrix.needsUpdate = true
    }
    const previous = new Matrix4()
    let lastReach = -1
    let lastMirror = false
    return (camera: Camera, quality: LightingQuality, mirror: boolean) => {
        camera.updateWorldMatrix(true, false)
        const reach =
            quality === 'performance'
                ? 0
                : quality === 'balanced'
                  ? 112
                  : Math.min(
                        1200,
                        Math.max(quality === 'ultra' ? 310 : 235, camera.position.y * 1.85),
                    )
        matrix.multiplyMatrices(camera.projectionMatrix, camera.matrixWorldInverse)
        if (matrix.equals(previous) && reach === lastReach && mirror === lastMirror) return
        previous.copy(matrix)
        lastReach = reach
        lastMirror = mirror
        frustum.setFromProjectionMatrix(matrix, camera.coordinateSystem, camera.reversedDepth)
        for (const { near, far, original, spheres, assignment } of batches) {
            let changed = false
            for (let i = 0; i < spheres.length; i++) {
                const sphere = spheres[i]
                const d = sphere.center.distanceToSquared(camera.position)
                // Leave an apron for shadows entering the view from the
                // sides. The rear-view cameras share the main frame buffers.
                const pad = 15 + 14 * sphere.radius
                const caster = reach > 0 && d <= (reach + pad) ** 2
                bounds.copy(sphere)
                bounds.radius += caster ? pad : 6
                const target = mirror || frustum.intersectsSphere(bounds) ? (caster ? 1 : 2) : 0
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
                if (assignment[i] === 1) near.instanceMatrix.array.set(row, n++ * 16)
                else far.instanceMatrix.array.set(row, f++ * 16)
            }
            upload(near, n)
            upload(far, f)
        }
    }
}
