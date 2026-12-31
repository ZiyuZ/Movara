import { CanvasTexture, DataTexture, LinearFilter, MathUtils } from 'three'
import { canvas, sequence } from './textures'

type Lot = { x: number; z: number; a: number; w: number; d: number }
export type SitePlan = {
    plots: (import('./skyVisibility').Building & { frontage: number })[]
    project?: boolean
    lamps: {
        x: number
        z: number
        a: number
        radius?: number
        intensity?: number
        storefront?: boolean
    }[]
    outlets: Lot[]
    beds: Lot[]
    shadows: Lot[]
}

export function twilight(degrees: number) {
    return 1 - MathUtils.smoothstep(degrees, -5, 9)
}

// Bake land use once, in the same local metre coordinates as the road mesh. Red
// selects paving, green stores ambient visibility, blue marks darker borders.
export function siteTexture({ project, plots, beds, shadows, lamps, outlets }: SitePlan) {
    let radius = 32
    for (const lots of [plots, beds, shadows, lamps])
        for (const p of lots) radius = Math.max(radius, Math.abs(p.x), Math.abs(p.z))
    const span = 2 * (radius + 48)
    if (project) return { span, illumination: lightMap(lamps, span, 512) }
    const size = Math.min(2048, 2 ** Math.ceil(Math.log2(span * 3)))
    const ctx = canvas(size)
    ctx.fillStyle = '#ffff00'
    ctx.fillRect(0, 0, size, size)
    ctx.translate(size / 2, size / 2)
    ctx.scale(size / span, size / span)
    function rect(p: Lot, width: number, depth: number, offset: number, fill: string, lateral = 0) {
        ctx.save()
        ctx.translate(p.x, p.z)
        ctx.rotate(-p.a)
        ctx.fillStyle = fill
        ctx.fillRect(lateral - width / 2, offset - depth / 2, width, depth)
        ctx.restore()
    }
    // Plant pocket gardens on the block interiors first. The continuous
    // apron between each storefront and the walk always takes precedence.
    const rnd = sequence(201)
    for (let x = -radius; x < radius; x += 32)
        for (let z = -radius; z < radius; z += 32) {
            if (rnd() < 0.19) continue
            const bed = {
                x: x + 6 + rnd() * 20,
                z: z + 6 + rnd() * 20,
                a: 0,
                w: 12 + rnd() * 16,
                d: 12 + rnd() * 16,
            }
            rect(bed, bed.w + 0.48, bed.d + 0.48, 0, '#ffff78')
            rect(bed, bed.w, bed.d, 0, '#00ff00')
        }
    for (const p of outlets) {
        rect(p, p.w, p.d + 3, (p.d - 3) / 2, '#ffff00')
        // A broad, darker strip of stone tapers in contrast towards the horizon.
        ctx.save()
        ctx.translate(p.x, p.z)
        ctx.rotate(-p.a)
        const fade = ctx.createLinearGradient(0, 0, 0, p.d)
        fade.addColorStop(0, '#ffffde')
        fade.addColorStop(1, '#ffff00')
        ctx.fillStyle = fade
        const width = Math.max(3, p.w - 14)
        ctx.fillRect(-width / 2, 0, width, p.d)
        ctx.restore()
    }
    for (const p of plots) {
        const apron = Math.max(2, p.frontage - p.d / 2 + 1)
        const depth = p.d + apron + 2
        rect(p, p.w + 3.6, depth, (2 - apron) / 2, '#ffff00')
        rect(p, p.w + 1, 0.32, -p.d / 2 - 1.98, '#ffff92')
    }
    for (const p of shadows) rect(p, p.w + 1.8, p.d + 1.8, 0, '#ffff00')
    for (const bed of beds) rect(bed, bed.w, bed.d, 0, '#00e200')
    for (const p of [...plots, ...shadows]) {
        const radius = Math.min(3, p.d * 0.7)
        for (let i = 6; i >= 0; i--) {
            const grow = (radius * i) / 6
            rect(p, p.w + grow, p.d + grow, 0, 'rgba(0,0,0,' + (0.16 - i * 0.024) + ')')
        }
    }
    const map = new CanvasTexture(ctx.canvas)
    map.flipY = false
    map.anisotropy = 4
    // Bake the overlapping photometric footprints once per site. The runtime
    // only varies their common output, independent of the number of lamp posts.
    return { map, span, illumination: lightMap(lamps, span, Math.min(size, 1024)) }
}

export type SiteTexture = ReturnType<typeof siteTexture>

// Linear additive masks. Red is the direct beam, green is the wider street
// fill and blue follows the shop-window switch independently of the lamps.
const streetSpill = [
    [-0.37, 0, 0.83, 0.62, 0.72, '255,0,0'],
    [0.37, 0, 0.83, 0.62, 0.72, '255,0,0'],
    [0, 0.18, 0.44, 0.38, 0.5, '255,0,0'],
    [0, 0, 1.36, 1.04, 0.69, '0,255,0'],
] as const
const windowSpill = [
    [0, 0, 0.65, 1, 0.84, '0,0,255'],
    // Broad, faint return from the apron keeps pedestrians visible beyond the canopy.
    [0, 0, 1.1, 1.92, 0.15, '0,0,255'],
] as const

function lightMap(lamps: SitePlan['lamps'], span: number, res: number) {
    const lit = canvas(res)
    lit.fillStyle = 'black'
    lit.fillRect(0, 0, res, res)
    lit.translate(res / 2, res / 2)
    lit.scale(res / span, res / span)
    lit.globalCompositeOperation = 'lighter'
    for (const { x, z, a, radius = 18, intensity = 1, storefront } of lamps) {
        lit.save()
        lit.translate(x, z)
        lit.rotate(-a)
        lit.scale(radius, radius)
        const lobes = storefront ? windowSpill : streetSpill
        for (const [offset, lateral, width, depth, peak, rgb] of lobes) {
            lit.save()
            lit.translate(offset, lateral)
            lit.scale(width, depth)
            const falloff = lit.createRadialGradient(0, 0, 0, 0, 0, 1)
            for (const [r, power] of [
                [0, 1],
                [0.34, 0.74],
                [0.72, 0.12],
                [1, 0],
            ])
                falloff.addColorStop(
                    r,
                    'rgba(' + rgb + ',' + MathUtils.clamp(power * peak * intensity, 0, 1) + ')',
                )
            lit.fillStyle = falloff
            lit.fillRect(-1, -1, 2, 2)
            lit.restore()
        }
        lit.restore()
    }
    const pixels = lit.getImageData(0, 0, res, res).data
    const illumination = new DataTexture(new Uint8Array(pixels.buffer), res, res)
    illumination.magFilter = illumination.minFilter = LinearFilter
    illumination.needsUpdate = true
    return illumination
}
