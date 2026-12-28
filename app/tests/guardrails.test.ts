import { expect, test } from 'bun:test'
import { Vector3 } from 'three'
import type { GuardrailRun } from '../src/generated'
import { drawRails, railSpans } from '../src/viewport/guardrailGeometry'
import { concreteBarriers } from '../src/viewport/concreteBarriers'

const center = new Vector3()
const run: GuardrailRun = {
    kind: 'Median',
    points: Array.from({ length: 901 }, (_, i) => ({ x: i / 10, y: 0, z: 0 })),
}

test('continuous rail keeps posts equally spaced when compacted, including at LOD seams', () => {
    const { spans, posts, steel } = railSpans([run], center)
    expect(spans.length).toBe(5)
    expect(posts).toBe(31)
    for (const distance of [0, 140, 220]) {
        const locations: number[] = []
        let bars = 0
        drawRails(spans, new Vector3(-distance, 0, 0), (slot, m) => {
            if (slot === 'base') locations.push(m.elements[12])
            if (slot === 'steel') bars++
        })
        expect(locations).toEqual(Array.from({ length: posts }, (_, i) => i * 3))
        if (distance === 0) expect(bars).toBe(steel)
        else expect(bars).toBeLessThan(steel)
    }
})

test('retains bends, grades and a reversal on a short collinear section', () => {
    const points = [
        { x: 0, y: 0, z: 0 },
        { x: 7, y: 0, z: 0 },
        { x: 5, y: 0, z: 0 },
        { x: 5, y: 6, z: 0 },
        { x: 5, y: 10, z: 1 },
    ]
    const { spans } = railSpans([{ kind: 'Bike', points }], center)
    expect(spans.map((s) => s.length)).toEqual([7, 2, 6, Math.sqrt(17)])
    expect(spans[3].b.y).toBe(1)
})

test('still draws the distant top bar and the plan-view divider, skipping empty runs', () => {
    const { spans } = railSpans([{ ...run, points: [] }, run], center)
    for (const eye of [undefined, new Vector3(0, 600, 0)]) {
        const slots: string[] = []
        drawRails(spans, eye, (slot) => slots.push(slot))
        expect(slots).toEqual(spans.map(() => 'steel'))
    }
})

test('concrete bases follow the road grade and never bridge a ramp opening', () => {
    const runs: GuardrailRun[] = [0, 22].map((x) => ({
        kind: 'Concrete',
        points: [
            { x, y: 2, z: 4 },
            { x: x + 10, y: 2, z: 5 },
        ],
        dimensions: [
            [0.4, 0.9],
            [0.24, 1.1],
        ],
    }))
    expect(railSpans(runs, center).spans.length).toBe(0)
    for (const flat of [false, true]) {
        const { positions, indices } = concreteBarriers(runs, center, flat)!
        expect(positions[2]).toBeCloseTo(-1.8)
        expect(positions.at(-1)).toBeCloseTo(-2.12)
        if (!flat) expect(positions[11 * 3 + 1]).toBeCloseTo(6.1)
        for (let i = 0; i < indices.length; i += 3) {
            const xs = [0, 1, 2].map((k) => positions[indices[i + k] * 3])
            expect(Math.max(...xs) - Math.min(...xs)).toBeLessThanOrEqual(10)
        }
    }
})
