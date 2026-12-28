import { type BufferGeometry, InstancedMesh } from 'three'
import { shadowOnly } from './daylight'
import { distantTree } from './treeDistance'

// A shadow map cannot resolve individual twigs and sprays in the next street.
// Reuse the visible trees' packed transforms, textures, alpha cutout and wind.
// Do not duplicate the instance matrix buffers for the shadow passes.
export function treeShadows(leaves: InstancedMesh[], trunks: InstancedMesh[]) {
    const mid = distantTree(leaves[1].geometry, 112)
    function caster(source: InstancedMesh, geometry: BufferGeometry) {
        const mesh = new InstancedMesh(geometry, source.material, 0)
        mesh.name = source.name + '-shadow'
        mesh.instanceMatrix = source.instanceMatrix
        mesh.layers.set(shadowOnly)
        mesh.castShadow = true
        source.add(mesh)
        return { mesh, source }
    }
    const casters = [
        caster(leaves[0], leaves[1].geometry),
        caster(trunks[0], trunks[1].geometry),
        caster(leaves[1], mid.leaves),
        caster(trunks[1], mid.trunk),
    ]
    return {
        update() {
            for (const { mesh, source } of casters) {
                mesh.count = source.count
                if (mesh.count) mesh.computeBoundingSphere()
            }
        },
        dispose() {
            for (const { mesh } of casters) {
                mesh.removeFromParent()
                mesh.dispose()
            }
            mid.trunk.dispose()
            mid.leaves.dispose()
        },
    }
}
