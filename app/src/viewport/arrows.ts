import { Shape, Vector2 } from 'three'
import type { PavementKind } from '@/generated'

// A six-metre stencil in road coordinates (+X forward, +Y left).
// Trace each side once, mirroring the right branch to keep one closed contour.
const shaft = 0.085,
    wing = 0.25
function branch(both: boolean, through: boolean) {
    const at = through || both ? -0.55 : 2.38
    const radius = 0.36
    const s = new Shape()
    s.moveTo(-3, -shaft)
    s.lineTo(at, -shaft)
    s.absarc(at, -radius, radius - shaft, Math.PI / 2, 0, true)
    s.lineTo(at + radius - shaft, -0.45)
    s.lineTo(at + radius - wing, -0.45)
    s.lineTo(at + radius, -(both ? 1.28 : through ? 1.37 : 2.05))
    s.lineTo(at + radius + wing, -0.45)
    s.lineTo(at + radius + shaft, -0.45)
    s.lineTo(at + radius + shaft, -radius)
    if (through) {
        s.quadraticCurveTo(at + radius + shaft, -shaft, at + 2 * radius, -shaft)
    } else if (!both) {
        s.absarc(at, -radius, radius + shaft, 0, Math.PI / 2, false)
        s.lineTo(-3, shaft)
    }
    return s.getPoints(10)
}

function outline(kind: PavementKind) {
    const s = new Shape()
    if (kind === 'arrow_uturn') {
        const r = 0.56,
            x = 2.355
        s.moveTo(-3, -r - shaft)
        s.absarc(x, 0, r + shaft, -Math.PI / 2, Math.PI / 2, false)
        s.lineTo(1.6, r + shaft)
        s.lineTo(1.6, r + wing)
        s.lineTo(0, r)
        s.lineTo(1.6, r - wing)
        s.lineTo(1.6, r - shaft)
        s.absarc(x, 0, r - shaft, Math.PI / 2, -Math.PI / 2, true)
        s.lineTo(-3, -r + shaft)
    } else if (kind.includes('merge')) {
        s.moveTo(-3, -0.8 - shaft)
        s.lineTo(-0.6, -0.8 - shaft)
        s.bezierCurveTo(0.26, -0.885, 0.86, -0.29, 1.68, 0.19)
        s.lineTo(1.76, 0.05)
        s.lineTo(3, 1.03)
        s.lineTo(1.51, 0.48)
        s.lineTo(1.59, 0.34)
        s.bezierCurveTo(0.78, -0.14, 0.2, -0.715, -0.6, -0.715)
        s.lineTo(-3, -0.715)
        return s.getPoints(14).map((p) => (kind.endsWith('left') ? p : new Vector2(p.x, -p.y)))
    } else {
        const straight = kind.includes('through'),
            left = kind.includes('left'),
            right = kind.includes('right')
        const arm = branch(left && right, straight)
        const mirror = () => arm.map((p) => new Vector2(p.x, -p.y)).reverse()
        if (!straight && !(left && right)) {
            const single = left ? mirror() : arm
            return single.map((p) => new Vector2(p.x, p.y + (left ? -0.79 : 0.79)))
        }
        const head = straight
            ? [
                  new Vector2(1.36, -shaft),
                  new Vector2(1.36, -wing),
                  new Vector2(3, 0),
                  new Vector2(1.36, wing),
                  new Vector2(1.36, shaft),
              ]
            : []
        return [
            ...(right ? arm : [new Vector2(-3, -shaft)]),
            ...head,
            ...(left ? mirror() : [new Vector2(-3, shaft)]),
        ]
    }
    return s.getPoints(14)
}
const shapes = new Map<PavementKind, Vector2[]>()
export function arrowOutline(kind: PavementKind) {
    let points = shapes.get(kind)
    if (!points) {
        points = outline(kind)
        shapes.set(kind, points)
    }
    return points
}
