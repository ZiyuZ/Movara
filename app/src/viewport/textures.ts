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

// One mipmapped atlas. Cracks, oil and litter use independent coordinates
// and masks on the ground. No decal meshes or depth offsets.
export function patina() {
    const n = 1024,
        ctx = canvas(n),
        rand = sequence(20834)
    ctx.fillStyle = 'black'
    ctx.fillRect(0, 0, n, n)
    ctx.globalCompositeOperation = 'lighter'
    ctx.lineCap = ctx.lineJoin = 'round'
    function fissure(x: number, y: number, a: number, length: number, thickness: number) {
        const points = new Path2D()
        points.moveTo(x, y)
        for (let i = 0; i < length; i++) {
            a += (rand() - 0.5) * 0.66
            const t = a + (rand() - 0.5) * 1.12
            const d = 2 + rand() * 7
            x += d * Math.cos(t)
            y += d * Math.sin(t)
            if (x < 5 || y < 5 || x > n - 5 || y > n - 5) break
            points.lineTo(x, y)
            if (thickness > 1.1 && rand() < 0.064)
                fissure(x, y, a + (rand() > 0.5 ? 1 : -1), length * 0.32, thickness * 0.5)
        }
        ctx.strokeStyle = '#360000'
        ctx.lineWidth = thickness * 2.8
        ctx.stroke(points)
        ctx.strokeStyle = '#c20000'
        ctx.lineWidth = thickness
        ctx.stroke(points)
    }
    for (let i = 0; i < 19; i++)
        fissure(rand() * n, rand() * n, rand() * 6.28, 15 + rand() * 51, 0.68 + rand() * 1.58)
    for (let i = 0; i < 68; i++) {
        const x = rand() * n,
            y = rand() * n
        for (let j = 0; j < 12; j++) {
            const u = x + rand() * 35,
                v = y + rand() * 42,
                r = 3 + rand() * 21
            const stain = ctx.createRadialGradient(u, v, 0, u, v, r)
            stain.addColorStop(0, '#005000')
            stain.addColorStop(1, '#000000')
            ctx.fillStyle = stain
            ctx.fillRect(u - r, v - r, r * 2, r * 2)
        }
    }
    for (let i = 0; i < 110; i++) {
        const x = rand() * n,
            y = rand() * n
        for (let j = 0; j < 5; j++) {
            ctx.save()
            ctx.translate(x + rand() * 66, y + rand() * 48)
            ctx.rotate(rand() * 6.28)
            const size = 0.52 + rand() * 0.69
            ctx.scale(size, size)
            ctx.fillStyle = rand() < 0.5 ? '#0000ad' : '#0000f6'
            ctx.beginPath()
            ctx.moveTo(-5, 0)
            ctx.quadraticCurveTo(-1, -5, 6, 0)
            ctx.quadraticCurveTo(1, 4, -5, 0)
            ctx.fill()
            ctx.restore()
        }
    }
    return tile(ctx, false)
}
