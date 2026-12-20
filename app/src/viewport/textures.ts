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
            const cloud =
                Math.sin((x * Math.PI) / 64 + Math.sin((y * Math.PI) / 32)) *
                Math.sin((y * Math.PI) / 128)
            const u = (x + 64 * (Math.floor(y / 64) % 2)) % 128,
                v = y % 64
            const joint = Math.min(u, v, 127 - u, 63 - v)
            // R asphalt aggregate, G staggered concrete paving, B stone reflectance.
            pixels.data[k] = 128 + grain * 65 + cloud * 7
            pixels.data[k + 1] =
                (joint === 0 ? 71 : joint === 1 ? 146 : 128) +
                grain * 14 +
                blocks[Math.floor(y / 64) * 4 + Math.floor(x / 128)] * 16
            pixels.data[k + 2] = 125 + grain * 95
            pixels.data[k + 3] = 255
            const blade = grain * 81 + cloud * 4 + Math.sin(((x + y) * Math.PI) / 128) * 2
            grass.data.set([188 + blade, 202 + blade, 150 + blade * 0.83, 255], k)
        }
    stone.putImageData(pixels, 0, 0)
    turf.putImageData(grass, 0, 0)
    const lawn = tile(turf)
    lawn.repeat.set(2000, 2000)
    return { lawn, stone: tile(stone, false) }
}

export function foliage() {
    const ctx = canvas(512),
        rand = sequence(270)
    ctx.fillStyle = '#7b846a'
    ctx.fillRect(0, 0, 512, 512)
    for (let i = 0; i < 18000; i++) {
        const x = rand() * 512,
            y = rand() * 512
        const k = Math.floor(76 + rand() * 179)
        ctx.fillStyle = 'rgb(' + k + ',' + k + ',' + Math.floor(k * 0.82) + ')'
        ctx.beginPath()
        ctx.ellipse(x, y, 2 + rand() * 3, 3 + rand() * 7, rand() * Math.PI, 0, 2 * Math.PI)
        ctx.fill()
    }
    return tile(ctx)
}
