import { PlaneGeometry, type Vector3 } from 'three'

export type SceneGround = {
    level: number
    cuts: [number, number, number, number][]
    tint?: string
    markPiers?: boolean
    /** These road IDs have their deck, abutments and supports in the scene GLB. */
    customBridges?: string[]
}

/** Allow project scenery to contain a below-grade road or car park. */
export function sceneGround(input: unknown): SceneGround | undefined {
    const g = input as SceneGround | undefined
    if (!g || !Number.isFinite(g.level) || !Array.isArray(g.cuts) || g.cuts.length > 64) return
    if (
        g.cuts.every(
            (cut) =>
                Array.isArray(cut) &&
                cut.length === 4 &&
                cut.every(Number.isFinite) &&
                cut[0] < cut[2] &&
                cut[1] < cut[3],
        )
    )
        return {
            level: g.level,
            cuts: g.cuts,
            markPiers: g.markPiers === true,
            customBridges:
                Array.isArray(g.customBridges) &&
                g.customBridges.every((road) => typeof road === 'string' && road.length)
                    ? g.customBridges
                    : undefined,
            tint: typeof g.tint === 'string' && /^#[\da-f]{6}$/i.test(g.tint) ? g.tint : undefined,
        }
}

// Retain the original grid for depth precision. Insert vertices on the cut
// edges instead of discarding fragments on every ground pixel in the shader.
export function groundPlane(center: Vector3, ground?: SceneGround) {
    const grid = Array.from({ length: 65 }, (_, i) => (i - 32) * 187.5)
    const cuts = ground?.cuts.map(([a, b, c, d]) => [
        a - center.x,
        b + center.z,
        c - center.x,
        d + center.z,
    ])
    if (!cuts?.length) return new PlaneGeometry(12000, 12000, 64, 64)
    const add = (axis: number) =>
        Array.from(
            new Set([
                ...grid,
                ...cuts
                    .flatMap((cut) => [cut[axis], cut[axis + 2]])
                    .filter((v) => Math.abs(v) < 6000),
            ]),
        ).sort((a, b) => a - b)
    const x = add(0)
    const y = add(1).reverse()
    const surface = new PlaneGeometry(12000, 12000, x.length - 1, y.length - 1)
    const indices = []
    for (let j = 0; j < y.length; j++) {
        for (let i = 0; i < x.length; i++) {
            const n = j * x.length + i
            surface.attributes.position.setXY(n, x[i], y[j])
            surface.attributes.uv.setXY(n, 0.5 + x[i] / 12000, 0.5 + y[j] / 12000)
            if (!i || !j) continue
            if (
                cuts.some(
                    ([a, b, c, d]) => x[i - 1] >= a && y[j] >= b && x[i] <= c && y[j - 1] <= d,
                )
            )
                continue
            indices.push(n - x.length - 1, n - 1, n - x.length, n - 1, n, n - x.length)
        }
    }
    surface.setIndex(indices)
    return surface
}
