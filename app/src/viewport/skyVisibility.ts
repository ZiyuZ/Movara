// Directional transfer, independent of weather. Each probe stores the cosine-
// weighted fraction of the hemisphere occupied by facades in four sectors.
// Relight this field at draw time, including when the sun or clouds move.
export type Building = { x: number; z: number; a: number; w: number; d: number; height: number; base?: number }
export type Visibility = ReturnType<typeof bakeVisibility>
const levels = 4
const spacing = 10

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
    return { data, size, ground, span, levels, spacing, x: 0, z: 0 }
}

// Sample the same volume as the shader, without a GPU readback. Blending
// the eye and the road ahead keeps the exposure continuous across cells.
function cell(v: Visibility, x: number, z: number, h: number) {
    const i = ((h * v.size + z) * v.size + x) * 4
    const d = v.data
    return (d[i] + d[i + 1] + d[i + 2] + d[i + 3]) / 1020
}

function shadeAt(v: Visibility, px: number, py: number, pz: number) {
    const u = ((px - v.x) / v.span + 0.5) * v.size - 0.5
    const w = ((pz - v.z) / v.span + 0.5) * v.size - 0.5
    const height = Math.max(0, (py - v.ground - 1.5) / v.spacing)
    const margin = Math.min(u, w, v.size - 1 - u, v.size - 1 - w)
    if (margin <= 0 || height >= v.levels) return 0
    const x = Math.floor(u), z = Math.floor(w), h = Math.floor(height)
    let shade = 0
    for (let k = h; k <= Math.min(h + 1, v.levels - 1); k++) {
        const a = cell(v, x, z, k) * (1 - (u - x)) + cell(v, x + 1, z, k) * (u - x)
        const b = cell(v, x, z + 1, k) * (1 - (u - x)) + cell(v, x + 1, z + 1, k) * (u - x)
        shade += (a + (b - a) * (w - z)) * (1 - Math.abs(k - height))
    }
    return shade * Math.min(1, margin / 4)
}

export function enclosure(
    probes: Visibility | undefined,
    eye: { x: number; y: number; z: number },
    forward: { x: number; z: number },
) {
    if (!probes) return 0
    return 0.4 * shadeAt(probes, eye.x, eye.y, eye.z)
        + 0.6 * shadeAt(probes, eye.x + forward.x * 8, eye.y, eye.z + forward.z * 8)
}

// Optional glTF scene extras from scripts/bake_sky_visibility.py. Limit both
// the compressed input and the inflated size for user-supplied projects.
export async function readVisibility(
    value: unknown,
    origin: { x: number; y: number; z: number },
): Promise<Visibility | undefined> {
    if (!value || typeof value !== 'object') return
    const { size, span, levels, spacing, ground, deflate } = value as Record<string, unknown>
    if (
        typeof size !== 'number' || !Number.isInteger(size) || size < 8 || size > 256 ||
        typeof levels !== 'number' || !Number.isInteger(levels) || levels < 2 || levels > 16 ||
        typeof span !== 'number' || !Number.isFinite(span) || span <= 0 ||
        typeof spacing !== 'number' || !Number.isFinite(spacing) || spacing <= 0 ||
        typeof ground !== 'number' || !Number.isFinite(ground) ||
        typeof deflate !== 'string' || deflate.length > size * size * levels * 6
    ) return
    try {
        const raw = atob(deflate)
        const bytes = new Uint8Array(raw.length)
        for (let i = 0; i < raw.length; i++) bytes[i] = raw.charCodeAt(i)
        const reader = new Blob([bytes]).stream()
            .pipeThrough(new DecompressionStream('deflate')).getReader()
        const data = new Uint8Array(size * size * levels * 4)
        let offset = 0
        for (;;) {
            const part = await reader.read()
            if (part.done) break
            if (part.value.length > data.length - offset) {
                await reader.cancel()
                return
            }
            data.set(part.value, offset)
            offset += part.value.length
        }
        if (offset === data.length)
            return { size, span, levels, spacing, data, ground: ground + origin.y, x: origin.x, z: origin.z }
    } catch {
        // Missing decoder or corrupt optional data: use the normal layout worker.
        return
    }
}
