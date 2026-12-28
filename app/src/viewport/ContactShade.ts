import { BufferGeometry, Float32BufferAttribute } from 'three'

// Local occlusion under an actor, including under a roof where there is
// no sun shadow. One vertex-alpha patch per actor shares a single draw.
export class ContactShade extends BufferGeometry {
    constructor() {
        super()
        const positions = [0, 0, 0]
        const colors = [1, 1, 1, 0.69]
        const indices: number[] = []
        const sides = 24
        // Rounded rectangle with a long, soft penumbra around the footprint.
        for (const [radius, opacity] of [
            [0.45, 0.63],
            [0.64, 0.51],
            [0.76, 0.31],
            [0.88, 0.08],
            [1, 0],
        ]) {
            const start = positions.length / 3
            const coord = (n: number) => 0.5 * radius * Math.sign(n) * Math.pow(Math.abs(n), 0.6)
            for (let i = 0; i < sides; i++) {
                const angle = (2 * Math.PI * i) / sides
                positions.push(coord(Math.cos(angle)), 0, -coord(Math.sin(angle)))
                colors.push(1, 1, 1, opacity)
                const a = start + i
                const b = start + ((i + 1) % sides)
                if (start === 1) indices.push(0, a, b)
                else indices.push(a - sides, a, b, b, b - sides, a - sides)
            }
        }
        this.setAttribute('position', new Float32BufferAttribute(positions, 3))
        this.setAttribute('color', new Float32BufferAttribute(colors, 4))
        this.setIndex(indices)
    }
}
