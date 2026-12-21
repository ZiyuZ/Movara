import { Shape, Vector2 } from 'three'
import type { PavementKind } from '@/generated'

// A six-metre stencil in road coordinates (+X forward, +Y left).
// Turning heads are stretched longitudinally for the driver's viewing angle.
const shaft = 0.2,
    wing = 0.525
function mirrored(points: Vector2[]) {
    return points.map((p) => new Vector2(p.x, -p.y)).reverse()
}

function singleTurn() {
    const s = new Shape()
    s.moveTo(-3, 0.48)
    s.lineTo(0.92, 0.48)
    s.bezierCurveTo(1.44, 0.48, 1.65, 0.27, 1.65, -0.09)
    s.lineTo(1.1, -0.09)
    s.lineTo(2.05, -0.89)
    s.lineTo(3, -0.09)
    s.lineTo(2.45, -0.09)
    s.bezierCurveTo(2.45, 0.55, 1.86, 0.88, 0.92, 0.88)
    s.lineTo(-3, 0.88)
    return s.getPoints(12)
}

function branch(through: boolean, tip: number) {
    const x = through ? -0.28 : 2.25
    const s = new Shape()
    s.moveTo(-3, -shaft)
    s.lineTo(x - 1.18, -shaft)
    s.bezierCurveTo(x - 0.63, -shaft, x - 0.33, -0.3, x - 0.33, -0.52)
    s.lineTo(x - 0.75, -0.52)
    s.lineTo(x, -tip)
    s.lineTo(x + 0.75, -0.52)
    s.lineTo(x + 0.33, -0.52)
    if (through) s.bezierCurveTo(x + 0.33, -0.28, x + 0.48, -shaft, x + 0.91, -shaft)
    else s.quadraticCurveTo(x + 0.33, -0.24, x + 0.02, 0)
    return s.getPoints(12)
}

function outline(kind: PavementKind) {
    const s = new Shape()
    if (kind === 'arrow_uturn') {
        const r = 0.54
        s.moveTo(-3, -r - shaft)
        s.absellipse(1.66, 0, 1.34, r + shaft, -Math.PI / 2, Math.PI / 2, false, 0)
        s.lineTo(1.4, r + shaft)
        s.lineTo(1.4, r + wing)
        s.lineTo(-0.45, r)
        s.lineTo(1.4, r - wing)
        s.lineTo(1.4, r - shaft)
        s.absellipse(1.66, 0, 0.59, r - shaft, Math.PI / 2, -Math.PI / 2, true, 0)
        s.lineTo(-3, -r + shaft)
        return s.getPoints(16)
    }
    if (kind.includes('merge')) {
        s.moveTo(-3, -0.98)
        s.lineTo(-0.55, -0.98)
        s.bezierCurveTo(0.14, -0.98, 0.77, -0.46, 1.35, -0.123)
        s.lineTo(1.512, -0.405)
        s.lineTo(3, 1.06)
        s.lineTo(0.987, 0.505)
        s.lineTo(1.15, 0.223)
        s.bezierCurveTo(0.57, -0.11, 0, -0.58, -0.55, -0.58)
        s.lineTo(-3, -0.58)
        const points = s.getPoints(14)
        return kind.endsWith('left') ? points : mirrored(points)
    }
    const straight = kind.includes('through'),
        left = kind.includes('left'),
        right = kind.includes('right')
    if (!straight && !(left && right)) return left ? mirrored(singleTurn()) : singleTurn()
    const compound = straight && left !== right
    const arm = branch(straight, compound ? 1.225 : 1.1)
    const base = left || right ? 0.9 : 0.8
    const points = [
        ...(right ? arm : [new Vector2(-3, -shaft)]),
        ...(straight
            ? [
                  new Vector2(base, -shaft),
                  new Vector2(base, -wing),
                  new Vector2(3, 0),
                  new Vector2(base, wing),
                  new Vector2(base, shaft),
              ]
            : []),
        ...(left ? mirrored(arm).slice(straight ? 0 : 1) : [new Vector2(-3, shaft)]),
    ]
    if (compound) {
        for (const p of points) p.y += (left ? -1 : 1) * 0.125
    }
    return points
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
