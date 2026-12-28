import { MeshoptSimplifier } from 'meshoptimizer/simplifier'

export interface Reduction {
    id: number
    index: Uint32Array
    positions: Float32Array
    attributes: Float32Array
}

// Index-only simplification. Penalize texture distortion and hard-normal
// changes at seams. All surviving vertices keep their exact skin bindings.
self.onmessage = async ({ data }: MessageEvent<Reduction>) => {
    const { id, index, positions, attributes } = data
    try {
        await MeshoptSimplifier.ready
        const reduce = (triangles: number, tolerance: number) =>
            MeshoptSimplifier.simplifyWithAttributes(
                index,
                positions,
                3,
                attributes,
                5,
                [0.055, 0.055, 0.04, 0.04, 0.04],
                null,
                triangles * 3,
                tolerance,
            )[0]
        const levels = [reduce(4600, 0.007), reduce(1900, 0.016)]
        self.postMessage({ id, levels }, { transfer: levels.map((a) => a.buffer) })
    } catch {
        self.postMessage({ id, levels: [] })
    }
}
