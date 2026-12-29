import { MeshoptSimplifier } from 'meshoptimizer/simplifier'

export interface Reduction {
    id: number
    index: Uint32Array<ArrayBuffer>
    positions: Float32Array<ArrayBuffer>
    attributes?: Float32Array<ArrayBuffer>
}

// Index-only simplification. Penalize texture distortion and hard-normal
// changes at seams. All surviving vertices keep their exact skin bindings.
self.onmessage = async ({ data }: MessageEvent<Reduction>) => {
    const { id, index, positions, attributes } = data
    try {
        await MeshoptSimplifier.ready
        if (!attributes) {
            // A closed vehicle's shadow has no UV or colour boundaries.
            // Physical units keep a long bus under the same 15 mm error
            // budget as a hatchback. The full model remains untouched.
            const [shell] = MeshoptSimplifier.simplify(index, positions, 3, 4500, 0.015, [
                'ErrorAbsolute', 'Prune',
            ])
            self.postMessage({ id, levels: [shell] }, { transfer: [shell.buffer] })
            return
        }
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
