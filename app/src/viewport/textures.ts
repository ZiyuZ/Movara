import { CanvasTexture, RepeatWrapping, SRGBColorSpace } from 'three'

export function canvas(size: number) {
    const node = document.createElement('canvas')
    node.width = node.height = size
    return node.getContext('2d')!
}

export function tile(ctx: CanvasRenderingContext2D, color = true) {
    const tex = new CanvasTexture(ctx.canvas)
    tex.wrapS = tex.wrapT = RepeatWrapping
    tex.anisotropy = 8
    if (color) tex.colorSpace = SRGBColorSpace
    return tex
}

// Repeatable across project swaps without changing Three's global random seed.
export function sequence(seed: number) {
    return () => (seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) / 4294967296
}

export function streetTextures() {
    const rand = sequence(2941),
        n = 512
    const stone = canvas(n),
        turf = canvas(n)
    const pixels = stone.createImageData(n, n),
        grass = turf.createImageData(n, n)
    const blocks = Array.from({ length: 32 }, () => rand() - 0.5)
    for (let y = 0; y < n; y++)
        for (let x = 0; x < n; x++) {
            const k = 4 * (y * n + x)
            const grain = rand() + rand() - 1
            const u = (x + 64 * (Math.floor(y / 64) % 2)) % 128,
                v = y % 64
            const joint = Math.min(u, v, 127 - u, 63 - v)
            // R asphalt aggregate, G staggered concrete paving, B stone reflectance.
            pixels.data[k] = 128 + grain * 65
            pixels.data[k + 1] =
                (joint === 0 ? 71 : joint === 1 ? 146 : 128) +
                grain * 14 +
                blocks[Math.floor(y / 64) * 4 + Math.floor(x / 128)] * 16
            pixels.data[k + 2] = 125 + grain * 95
            pixels.data[k + 3] = 255
            const blade = grain * 81
            grass.data.set([188 + blade, 202 + blade, 150 + blade * 0.83, 255], k)
        }
    stone.putImageData(pixels, 0, 0)
    turf.putImageData(grass, 0, 0)
    const lawn = tile(turf)
    return { lawn, stone: tile(stone, false) }
}

// A distant city panorama for view-dependent window reflections. The horizon
// is shared by all facades, without rendering a cube camera per building.
export function skyline() {
    const ctx = canvas(1024),
        rand = sequence(734)
    ctx.canvas.height = 512
    const sky = ctx.createLinearGradient(0, 0, 0, 512)
    sky.addColorStop(0, '#799ab8')
    sky.addColorStop(0.47, '#dae6ed')
    sky.addColorStop(0.5, '#ced9db')
    sky.addColorStop(0.51, '#606d6f')
    sky.addColorStop(1, '#465259')
    ctx.fillStyle = sky
    ctx.fillRect(0, 0, 1024, 512)
    for (let layer = 0; layer < 2; layer++) {
        for (let x = 0; x < 1024;) {
            const w = 13 + Math.floor(rand() * 52)
            const h = 24 + Math.floor(rand() ** 2 * 118)
            ctx.fillStyle = layer ? '#526777' : '#94a6af'
            ctx.fillRect(x, 263 - h, w, h)
            ctx.fillStyle = layer ? '#8296a0' : '#b6c5ce'
            ctx.fillRect(x, 263 - h, w * 0.26, h)
            for (let y = 266 - h; y < 260; y += 7) {
                ctx.fillStyle = 'rgba(28,40,53,.38)'
                ctx.fillRect(x + 1, y, w - 2, 4)
            }
            x += w + Math.floor(6 + rand() * 51)
        }
    }
    for (let i = 0; i < 240; i++) {
        ctx.fillStyle = rand() > 0.5 ? '#435750' : '#324443'
        ctx.beginPath()
        ctx.arc(rand() * 1024, 247 + rand() * 17, 4 + rand() * 13, 0, Math.PI * 2)
        ctx.fill()
    }
    return tile(ctx)
}
