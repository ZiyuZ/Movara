import { expect, test } from 'bun:test'
import { KeyboardAxes } from '../src/store/keyboardAxes'

test('short taps ease into braking and Space still overrides the pedal immediately', () => {
    const pedal = new KeyboardAxes()
    const keys = new Set(['KeyW', 'KeyS'])
    pedal.sample(keys, 1000)
    expect(pedal.brake).toBeGreaterThan(0)
    pedal.sample(keys, 1100)
    expect(pedal.brake).toBeLessThan(0.2)
    expect(pedal.throttle).toBe(0)
    pedal.sample(keys, 1500)
    expect(pedal.brake).toBeCloseTo(0.52, 2)
    pedal.sample(keys, 2100)
    expect(pedal.brake).toBe(1)
    keys.clear()
    pedal.sample(keys, 2200)
    expect(pedal.brake).toBe(0)
    keys.add('Space')
    pedal.sample(keys, 2210)
    expect(pedal.brake).toBe(1)
    pedal.clear()
    expect(pedal.brake).toBe(0)
})
