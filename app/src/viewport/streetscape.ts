import { CanvasTexture, MathUtils } from 'three'
import { canvas } from './textures'

type Lot = { x: number; z: number; a: number; w: number; d: number }
export type SitePlan = {
    plots: (Lot & { frontage: number; walk: number; plaza: boolean })[]
    lamps: { x: number; z: number; a: number }[]
    beds: Lot[]
    shadows: Lot[]
}

export function twilight(degrees: number) {
    return 1 - MathUtils.smoothstep(degrees, -5, 9)
}

// Bake land use once, in the same local metre coordinates as the road mesh. Red
// selects paving, green stores ambient visibility, blue marks darker borders.
export function siteTexture({ plots, beds, shadows, lamps }: SitePlan) {
    let radius = 32
    for (const lots of [plots, beds, shadows, lamps])
        for (const p of lots) radius = Math.max(radius, Math.abs(p.x), Math.abs(p.z))
    const span = 2 * (radius + 48)
    const size = Math.min(2048, 2 ** Math.ceil(Math.log2(span * 3)))
    const ctx = canvas(size)
    ctx.fillStyle = '#00ff00'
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
    for (const p of plots) {
        const apron = p.frontage
            ? Math.min(p.plaza ? Infinity : 7.8, p.frontage - p.d / 2 + 1)
            : 2.5
        const back = 2.5
        const d = p.d + apron + back
        for (const border of [0.38, 0]) {
            const fill = border ? '#ffffff' : '#ffff00'
            rect(p, p.w + 5 + border * 2, d + border * 2, (back - apron) / 2, fill)
            if (p.frontage && !p.plaza)
                rect(p, 3.3 + border * 2, p.frontage + 2, -p.frontage / 2, fill, p.walk)
        }
    }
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
    const res = Math.min(size, 1024)
    const lit = canvas(res)
    lit.translate(res / 2, res / 2)
    lit.scale(res / span, res / span)
    lit.globalCompositeOperation = 'lighter'
    for (const { x, z, a } of lamps) {
        lit.save()
        lit.translate(x, z)
        lit.rotate(-a)
        lit.scale(18, 12)
        const falloff = lit.createRadialGradient(0, 0, 0, 0, 0, 1)
        for (const [r, power] of [
            [0, 0.94],
            [0.26, 0.71],
            [0.56, 0.28],
            [0.84, 0.04],
            [1, 0],
        ]) {
            falloff.addColorStop(r, 'rgba(255,255,255,' + power + ')')
        }
        lit.fillStyle = falloff
        lit.fillRect(-1, -1, 2, 2)
        lit.restore()
    }
    const illumination = new CanvasTexture(lit.canvas)
    illumination.flipY = false
    return { map, span, illumination }
}
