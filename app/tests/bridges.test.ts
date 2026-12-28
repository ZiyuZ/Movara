import { test, expect } from 'bun:test'
import { Vector3 } from 'three'
import { deckSpans, pierCheck, railLimits } from '../src/viewport/bridgeClearance'
import { kerbOutline } from '../src/viewport/junctions'
import type { PavementMark } from '../src/generated'

const v = (x: number, y: number, z = 0) => ({ x, y, z })

test('the ground index tests the deck below a pier, including negative cells and long triangles', () => {
    const check = pierCheck(
        new Float32Array([
            -30, 0, -23, -15, 0, -23, -24, 0, -36, 10, 10, 5, 16, 10, 5, 14, 10, 11, -9000, 0, 100,
            9000, 0, 100, 0, 0, 110,
        ]),
        0,
    )
    expect(check(new Vector3(-24, 12, -24), 6)).toBe(true)
    expect(check(new Vector3(13, 10, 7), 8)).toBe(false)
    expect(check(new Vector3(13, 18, 7), 8)).toBe(true)
    expect(check(new Vector3(4, 10, 104), 6)).toBe(true)
    expect(check(new Vector3(70, 10, 0), 6)).toBe(false)
})

test('keep the pair of rails off a gore without affecting the outside or a stacked carriageway', () => {
    const s = Array.from({ length: 101 }, (_, i) => i)
    const edge = s.map((x) => v(x, 0.02 * x, 10))
    const mark: PavementMark = {
        id: 'd',
        name: 'Gore',
        center: v(30, 0.3, 10),
        length: 28,
        width: 0.95,
        heading: 0,
        road_s: 30,
        kind: 'gore',
        lane_index: null,
        contours: [[v(29, 0, 10), v(29, 0.6, 10), v(28, 0.3, 10)]],
    }
    expect(railLimits(edge, s, [mark])[0]).toBeCloseTo(44, 1)
    expect(railLimits(edge.slice().reverse(), s, [mark])[1]).toBeCloseTo(56, 1)
    expect(
        railLimits(
            s.map((x) => v(x, 0, 10)),
            s,
            [mark],
        )[0],
    ).toBeCloseTo(44, 1)
    expect(
        railLimits(
            s.map((x) => v(x, 4, 10)),
            s,
            [mark],
        ),
    ).toEqual([0, 100])
    expect(
        railLimits(
            s.map((x) => v(x, 0, 5)),
            s,
            [mark],
        ),
    ).toEqual([0, 100])
})

test('simplifying a span preserves end points, split positions and the elevation of both edges', () => {
    const s = Array.from({ length: 121 }, (_, i) => i / 2)
    const left = s.map((x) => v(x, 0, 8))
    const right = s.map((x) => v(x, 5, 8))
    const spans = deckSpans(left, right, s, [24])
    expect(spans[0]).toBe(0)
    expect(spans.at(-1)).toBe(120)
    expect(spans.length).toBeLessThan(9)
    expect(spans).toContain(48)
    right[27].z += 0.02
    expect(deckSpans(left, right, s, [])).toContain(27)
})

test('a wide divided intersection fills to the curb returns only if a complete flat ring exists', () => {
    const a = [v(23, 11), v(20, 11), v(13, 18), v(13, 21)]
    const b = [v(-13, 21), v(-13, 18), v(-20, 11), v(-23, 11)]
    const c = [v(-23, -11), v(-20, -11), v(-13, -18), v(-13, -21)]
    const d = [v(13, -21), v(13, -18), v(20, -11), v(23, -11)]
    expect(kerbOutline([a, c, d, b])).toEqual([...a, ...b, ...c, ...d])
    expect(kerbOutline([a, c, b])).toBeNull()
    expect(kerbOutline([a, b, c, d, b])).toBeNull()
    c[1].z = 4
    expect(kerbOutline([a, b, c, d])).toBeNull()
})
