import { Color, Vector3 } from 'three'
import type { GuardrailRun } from '@/generated'
import { toThree } from '@/lib/coords'

const foot = new Color('#949692')
const face = new Color('#bdbeb7')
const crown = new Color('#deded6')

// The coping and toe share stations with the collision envelope. A new
// run starts after every opening, even if it belongs to the same object.
export function concreteBarriers(runs: GuardrailRun[], center: Vector3, flat: boolean) {
    const positions: number[] = [],
        colors: number[] = [],
        indices: number[] = []
    const stride = flat ? 2 : 8
    function quad(a: number, b: number, c: number, d: number) {
        indices.push(a, b, c, a, c, d)
    }
    for (const { kind, points, dimensions } of runs) {
        if (kind !== 'Concrete' || points.length < 2) continue
        const start = positions.length / 3
        const axis = points.map((p) => toThree(p).sub(center))
        for (let i = 0; i < axis.length; ++i) {
            const p = axis[i],
                a = axis[i - 1] ?? p,
                b = axis[i + 1] ?? p
            const length = Math.hypot(b.x - a.x, b.z - a.z) || 1
            const nx = (b.z - a.z) / length,
                nz = (a.x - b.x) / length
            const [width, h] = dimensions?.[i] ?? [0.42, 0.88]
            const r = width / 2
            const base = positions.length / 3
            function vertex(offset: number, height: number, tint: Color) {
                positions.push(p.x + nx * offset, p.y + height, p.z + nz * offset)
                colors.push(tint.r, tint.g, tint.b)
            }
            if (flat) {
                vertex(-r, 0.12, face)
                vertex(r, 0.12, face)
            } else {
                // Keep the top bevel on tall sections between uneven decks.
                const rise = Math.min(0.73, h * 0.84)
                vertex(-r, -0.09, foot)
                vertex(-r, h - rise, foot)
                vertex(-0.59 * r, h - 0.66 * rise, face)
                vertex(-0.46 * r, h, crown)
                vertex(0.46 * r, h, crown)
                vertex(0.59 * r, h - 0.66 * rise, face)
                vertex(r, h - rise, foot)
                vertex(r, -0.09, foot)
                if (i === 0 || i === axis.length - 1)
                    for (let j = 0; j < 3; j++)
                        quad(base + j, base + j + 1, base + 6 - j, base + 7 - j)
            }
            if (base === start) continue
            for (let j = 0; j < stride - 1; ++j) {
                const k = base + j
                quad(k - stride, k, k + 1, k + 1 - stride)
            }
        }
    }
    if (!positions.length) return null
    return {
        positions: new Float32Array(positions),
        colors: new Float32Array(colors),
        indices: new Uint32Array(indices),
    }
}
