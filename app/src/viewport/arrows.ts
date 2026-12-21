import { Shape, Vector2 } from 'three'
import type { PavementKind } from '@/generated'

// Figure 43, line 34. Dimensions below are centimetres, measured forward
// from the tail and left of the shaft. Convert once to a centred 3 m mark.
const half = 7.5
const p = (s: number, t: number) => new Vector2(s, t)
const mirror = (points: Vector2[]) => points.map(({ x, y }) => p(x, -y)).reverse()
const head = () => [p(180, -half), p(180, -22.5), p(300, 0), p(180, 22.5), p(180, half)]

// Keep the two 45-degree shoulders and the asymmetric 50/30/30/45 barb.
function arm(through: boolean) {
    const reach = 40
    const wing = 20
    const start = through ? 20 : 150
    const low = start + reach
    const edge = half + reach
    return [
        p(low + 60, edge),
        p(low + 110, edge),
        p(low + 30, edge + wing),
        p(low - 45, edge),
        p(low, edge),
        p(start, half),
    ]
}
function turn(left: boolean, right: boolean, through: boolean): Vector2[] {
    if (right && !left) return mirror(turn(true, false, through))
    const branch = arm(through)
    const points = [p(0, -half)]
    if (right) points.push(...mirror(branch))
    if (through) {
        if (right) points.push(p(80, -half))
        points.push(...head())
        if (left) points.push(p(80, half))
    } else if (right) points.push(p(202.5, 0))
    else points.push(p(195, -half))
    if (left) points.push(...branch)
    points.push(p(0, half))
    return points
}
function returnTurn(kind: PavementKind) {
    const alone = kind === 'arrow_uturn'
    const w = alone ? 10 : half
    const radius = alone ? 35 : 22.5
    const centre = alone ? 255 : 117
    const s = new Shape()
    s.moveTo(0, -w)
    if (alone) s.lineTo(centre, -w)
    else {
        const top = kind === 'arrow_left_uturn' ? [p(195, -half), ...arm(false)] : head()
        for (const v of top) s.lineTo(v.x, v.y)
    }
    // Join the outer arc at its exact intersection with the left shaft edge.
    s.absarc(
        centre,
        radius,
        radius + w,
        alone ? -Math.PI / 2 : -Math.asin((radius - w) / (radius + w)),
        Math.PI / 2,
        false,
    )
    const base = alone ? 200 : 100
    const axis = 2 * radius
    s.lineTo(base, axis + w)
    s.lineTo(base, axis + 3 * w)
    s.lineTo(alone ? 80 : 0, axis)
    s.lineTo(base, axis - 3 * w)
    s.lineTo(base, axis - w)
    s.absarc(centre, radius, radius - w, Math.PI / 2, -Math.PI / 2, true)
    s.lineTo(0, w)
    return s.getPoints(16)
}
function merge() {
    const s = new Shape()
    const a = Math.PI / 8,
        c = Math.cos(a),
        d = Math.sin(a)
    const wing = (t: number) => s.lineTo(300 - 120 * c - t * d, 67.5 - 120 * d + t * c)
    s.moveTo(0, -half)
    s.lineTo(76, -half)
    s.bezierCurveTo(125, -half, 162, 0, 300 - 120 * c + half * d, 67.5 - 120 * d - half * c)
    wing(-22.5)
    s.lineTo(300, 67.5)
    wing(22.5)
    wing(half)
    s.bezierCurveTo(156, 13, 122, half, 76, half)
    s.lineTo(0, half)
    return s.getPoints(14)
}
function outline(kind: PavementKind) {
    if (kind.endsWith('uturn')) return returnTurn(kind)
    if (kind.includes('merge')) return kind.endsWith('left') ? merge() : mirror(merge())
    return turn(kind.includes('left'), kind.includes('right'), kind.includes('through'))
}
const shapes = new Map<PavementKind, Vector2[]>()
export function arrowOutline(kind: PavementKind) {
    let points = shapes.get(kind)
    if (!points) {
        points = outline(kind)
        const offsets = points.map((v) => v.y)
        const centre = (Math.min(...offsets) + Math.max(...offsets)) / 2
        for (const v of points) v.set((v.x - 150) / 100, (v.y - centre) / 100)
        shapes.set(kind, points)
    }
    return points
}
