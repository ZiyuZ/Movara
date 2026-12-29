import { Color, type BufferAttribute, type InstancedMesh } from 'three'

const white = new Color(0xffffff)

// Pipeline compilation can precede the first frame containing an actor.
export function initInstanceColors(mesh: InstancedMesh) {
    if (!mesh.instanceMatrix.count) return
    mesh.setColorAt(0, white)
    if (mesh.instanceColor) mesh.instanceColor.needsUpdate = true
}

// Three's WebGPU backend re-uploads DynamicDrawUsage attributes on every
// pass, even after the first pass consumes the dirty range. Use versioned
// attributes for an actor batch and publish only its populated prefix.
export function publishInstances(attr: BufferAttribute, count: number) {
    if (!count) return
    attr.clearUpdateRanges()
    attr.addUpdateRange(0, count * attr.itemSize)
    attr.needsUpdate = true
}

export function publishBatch(mesh: InstancedMesh) {
    publishInstances(mesh.instanceMatrix, mesh.count)
    if (mesh.instanceColor) publishInstances(mesh.instanceColor, mesh.count)
    mesh.boundingSphere = null
    mesh.boundingBox = null
}
