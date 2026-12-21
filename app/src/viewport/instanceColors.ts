import { Color, type InstancedMesh } from 'three'

const white = new Color(0xffffff)

// Pipeline compilation can precede the first frame containing an actor.
export function initInstanceColors(mesh: InstancedMesh) {
    if (!mesh.instanceMatrix.count) return
    mesh.setColorAt(0, white)
    if (mesh.instanceColor) mesh.instanceColor.needsUpdate = true
}
