import sharp from 'sharp'
import { sequence } from '../src/viewport/textures'

// A spray grows from the lower centre of an ez-tree quad. Vary the light
// across the midrib and keep the gaps between the lobes in the alpha mask.
export async function sprayMap(plane: boolean) {
    const random = sequence(plane ? 185 : 738)
    const shapes: string[] = []
    const outline = plane
        ? 'M0 0 L-32 -6 -29 -20 -48 -35 -32 -37 -36 -63 -15 -54 0 -94'
        : 'M0 0 Q-49 -43 0 -100'
    function twig(x: number, y: number, angle: number, length: number, depth: number) {
        const dx = length * Math.sin(angle), dy = -length * Math.cos(angle)
        shapes.push(`<path d="M${x} ${y}l${dx} ${dy}" stroke="#73603b" stroke-width="${2 + depth * 4}"/>`)
        const count = depth ? 7 : 9
        for (let i = 0; i < count; i++) {
            const f = 0.18 + i * 0.82 / (count - 1)
            const a = angle + (i === count - 1 ? 0 : (i % 2 ? -1 : 1) * (0.48 + random() * 0.7))
            const px = x + f * dx, py = y + f * dy
            if (depth) {
                twig(px, py, a, length * (0.42 + random() * 0.17), depth - 1)
                continue
            }
            const size = (plane ? 1.08 : 1.35) * (0.65 + random() * 0.48)
            const tone = 0.52 + 0.31 * random() + 0.17 * f
            const hue = plane ? 142 : 112
            const green = plane ? 175 : 157
            const blue = plane ? 65 : 80
            shapes.push(`<g transform="translate(${px} ${py}) rotate(${a * 57.296}) scale(${size})">`)
            for (const side of [-1, 1]) {
                const t = tone + side * 0.07
                const rgb = [hue, green, blue].map(c => Math.round(c * t))
                shapes.push(`<path transform="scale(${side} 1)" fill="rgb(${rgb})" d="${outline} Z"/>`)
            }
            shapes.push('<path d="M0 0V-83M0 -23L-18 -45M0 -32L17 -49" stroke="#dee891" opacity=".48" stroke-width="1.7"/></g>')
        }
    }
    twig(512, 980, -0.04, 460, 2)
    return sharp(Buffer.from(`<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024">${shapes.join('')}</svg>`))
        .resize(768).png({ palette: true }).toBuffer()
}

// Tileable exfoliating bark. Wrap every patch across both texture seams.
export async function planeBark() {
    const random = sequence(488)
    const patches = []
    for (let j = 0; j < 520; j++) {
        const x = random() * 512, y = random() * 512, r = 3 + 42 * random() ** 3
        const fill = ['#c7bf95', '#887f61', '#f0e7ca', '#aaa681'][j % 4]
        const points = []
        for (let i = 0; i < 28; i++) {
            const a = i * Math.PI / 14
            const d = r * (0.55 + random() * 0.5)
            points.push([Math.cos(a) * d, Math.sin(a) * d * 1.45])
        }
        for (const u of [x, x < 256 ? x + 512 : x - 512])
            for (const v of [y, y < 256 ? y + 512 : y - 512])
                if (u > -50 && u < 562 && v > -70 && v < 582)
                    patches.push(`<polygon transform="translate(${u} ${v})" fill="${fill}" points="${points.join(' ')}"/>`)
    }
    return sharp(Buffer.from(`<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512"><rect width="512" height="512" fill="#aba381"/>${patches.join('')}</svg>`))
        .jpeg({ quality: 86 }).toBuffer()
}
