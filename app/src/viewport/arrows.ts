import { Shape, type Vector2 } from 'three'
import type { PavementKind } from '@/generated'

// Trace the outside of a 4 × 2.2 m stencil once. +X is travel, +Y is left.
// Two branches share the stem boundary; there are no overlapping paint strips.
function outline(kind: PavementKind) {
    const s = new Shape()
    if (kind === 'arrow_uturn') {
        s.moveTo(-2, -0.66)
        s.lineTo(1.15, -0.66)
        s.absarc(1.15, 0, 0.66, -Math.PI / 2, Math.PI / 2, false)
        s.lineTo(0.38, 0.66)
        s.lineTo(0.38, 0.99)
        s.lineTo(-0.72, 0.55)
        s.lineTo(0.38, 0.11)
        s.lineTo(0.38, 0.44)
        s.lineTo(1.15, 0.44)
        s.absarc(1.15, 0, 0.44, Math.PI / 2, -Math.PI / 2, true)
        s.lineTo(-2, -0.44)
    } else if (kind.includes('merge')) {
        const sign = kind.endsWith('left') ? 1 : -1
        s.moveTo(-2, -0.76 * sign)
        s.lineTo(-0.6, -0.76 * sign)
        s.bezierCurveTo(0.1, -0.76 * sign, 0.36, -0.29 * sign, 0.96, 0.08 * sign)
        s.lineTo(1.12, -0.22 * sign)
        s.lineTo(2, 0.97 * sign)
        s.lineTo(0.55, 0.62 * sign)
        s.lineTo(0.82, 0.27 * sign)
        s.bezierCurveTo(0.22, -0.11 * sign, 0.03, -0.54 * sign, -0.6, -0.54 * sign)
        s.lineTo(-2, -0.54 * sign)
    } else {
        const through = kind.includes('through'),
            left = kind.includes('left'),
            right = kind.includes('right')
        const x = through ? -0.35 : 1.14
        s.moveTo(-2, -0.11)
        if (right) {
            s.lineTo(x - 0.48, -0.11)
            s.quadraticCurveTo(x - 0.11, -0.11, x - 0.11, -0.48)
            s.lineTo(x - 0.11, -0.55)
            s.lineTo(x - 0.48, -0.5)
            s.lineTo(x, -1.1)
            s.lineTo(x + 0.48, -0.5)
            s.lineTo(x + 0.11, -0.55)
            s.lineTo(x + 0.11, -0.48)
            if (through) s.quadraticCurveTo(x + 0.11, -0.11, x + 0.62, -0.11)
        }
        if (through) {
            s.lineTo(0.77, -0.11)
            s.lineTo(0.71, -0.46)
            s.lineTo(2, 0)
            s.lineTo(0.71, 0.46)
            s.lineTo(0.77, 0.11)
        } else if (left && right) {
            s.lineTo(x + 0.11, 0.48)
        } else if (left) {
            s.lineTo(x - 0.48, -0.11)
            s.quadraticCurveTo(x + 0.11, -0.11, x + 0.11, 0.48)
        } else {
            s.quadraticCurveTo(x + 0.11, 0.11, x - 0.48, 0.11)
        }
        if (left) {
            if (through) {
                s.lineTo(x + 0.62, 0.11)
                s.quadraticCurveTo(x + 0.11, 0.11, x + 0.11, 0.48)
            }
            s.lineTo(x + 0.11, 0.55)
            s.lineTo(x + 0.48, 0.5)
            s.lineTo(x, 1.1)
            s.lineTo(x - 0.48, 0.5)
            s.lineTo(x - 0.11, 0.55)
            s.lineTo(x - 0.11, 0.48)
            s.quadraticCurveTo(x - 0.11, 0.11, x - 0.48, 0.11)
        }
        s.lineTo(-2, 0.11)
    }
    s.closePath()
    return s.getPoints(12)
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
