import { expect, test } from 'bun:test'
import { hazeSpan } from '../src/viewport/daylight'

test('street-level, horizon and intentional fog keep the configured visibility', () => {
    expect(hazeSpan(2400, 250, 2, 1)).toBe(2150)
    expect(hazeSpan(2400, 250, 2260, 0)).toBe(2150)
    expect(hazeSpan(100, 5, 2260, 1)).toBe(95)
    expect(hazeSpan(0, 0, 2, 1)).toBe(1)
})

test('clear overhead views progressively lose less contrast than long horizontal sight lines', () => {
    const overhead = hazeSpan(2000, 0, 2260, 1)
    const angled = hazeSpan(2000, 0, 2260, 0.45)
    expect(2260 / overhead).toBeLessThan(0.15)
    expect(angled).toBeGreaterThan(2000)
    expect(angled).toBeLessThan(overhead)
    expect(hazeSpan(2000, 0, 500, 1)).toBeLessThan(overhead)
    expect(hazeSpan(1200, 0, 2260, 1)).toBeLessThan(overhead)
})
