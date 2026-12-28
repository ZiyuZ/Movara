// Directional transfer, independent of weather. Each probe stores the cosine-
// weighted fraction of the hemisphere occupied by facades in four sectors.
// Relight this field at draw time, including when the sun or clouds move.
export type Building = { x: number; z: number; a: number; w: number; d: number; height: number; base?: number }
export type Visibility = ReturnType<typeof bakeVisibility>
export const levels = 4
export const spacing = 10

export function bakeVisibility(buildings: Building[], ground: number) {
    const radius = buildings.reduce((r, b) => Math.max(r, Math.abs(b.x), Math.abs(b.z)), 0)
    const span = Math.ceil(radius + 60) * 2
    const size = Math.min(256, Math.ceil(span / 3))
    const pitch = span / size
    const roof = new Float32Array(size * size)
    for (const b of buildings) {
        const reach = Math.hypot(b.w, b.d) / 2
        const index = (x: number) =>
            Math.max(0, Math.min(size - 1, Math.floor(x / pitch + size / 2)))
        const cos = Math.cos(b.a),
            sin = Math.sin(b.a)
        for (let j = index(b.z - reach); j <= index(b.z + reach); j++) {
            const z = (j + 0.5) * pitch - span / 2 - b.z
            for (let i = index(b.x - reach); i <= index(b.x + reach); i++) {
                const x = (i + 0.5) * pitch - span / 2 - b.x
                if (
                    Math.abs(x * cos - z * sin) <= b.w / 2 &&
                    Math.abs(x * sin + z * cos) <= b.d / 2
                ) {
                    const cell = j * size + i
                    roof[cell] = Math.max(roof[cell], b.height)
                }
            }
        }
    }
    // Trace 16 azimuths at four heights in the layout worker. A vertical wall
    // blocking elevation alpha removes sin²(alpha) of horizontal irradiance.
    const data = new Uint8Array(size * size * levels * 4)
    const slopes = new Float32Array(levels)
    for (let k = 0; k < 16; k++) {
        const angle = ((k - 1.5) * Math.PI) / 8
        const ray = []
        for (let step = 1; step * pitch < 92; step += Math.max(1, step * 0.19)) {
            const x = Math.round(step * Math.cos(angle)),
                z = Math.round(step * Math.sin(angle))
            ray.push({ x, z, inv: 1 / (pitch * Math.hypot(x, z)) })
        }
        for (let z = 0; z < size; z++)
            for (let x = 0; x < size; x++) {
                const cell = z * size + x
                slopes.fill(0)
                for (const r of ray) {
                    const u = x + r.x,
                        v = z + r.z
                    if (u < 0 || v < 0 || u >= size || v >= size) break
                    const h = roof[v * size + u] - 1.5
                    for (let level = 0; level < levels && h > level * spacing; level++)
                        slopes[level] = Math.max(slopes[level], (h - level * spacing) * r.inv)
                }
                let offset = cell * 4 + (k >> 2)
                for (let level = 0; level < levels; level++) {
                    const slope = slopes[level]
                    data[offset] += Math.round((63 * slope * slope) / (1 + slope * slope))
                    offset += size * size * 4
                }
            }
    }
    return { data, size, ground, span }
}

// Meter a few metres ahead of the eye to anticipate emerging from shade.
// This reads the CPU bake, never the framebuffer.
export function enclosure(
    probes: Visibility | undefined,
    eye: { x: number; y: number; z: number },
    forward: { x: number; z: number },
) {
    if (!probes) return 0
    const { size, span, data, ground } = probes
    const x = Math.floor(((eye.x + forward.x * 7) / span + 0.5) * size)
    const z = Math.floor(((eye.z + forward.z * 7) / span + 0.5) * size)
    if (x < 0 || x >= size || z < 0 || z >= size) return 0
    const h = Math.max(0, Math.round((eye.y - ground - 1.5) / spacing))
    if (h >= levels) return 0
    const i = ((h * size + z) * size + x) * 4
    return (data[i] + data[i + 1] + data[i + 2] + data[i + 3]) / 1020
}
