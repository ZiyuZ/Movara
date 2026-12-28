import { expect, test } from 'bun:test'
import { signMount, signPrint, signProfile, signTray } from '../src/viewport/streetSigns'

test('different artwork shares the same tray and the panel is clear of its post', () => {
    const limit = signProfile({ kind: 'speed_limit', mps: 30 / 3.6 })
    const other = signProfile({ kind: 'no_entry' })
    expect(other.key).not.toBe(limit.key)
    const tray = signTray(limit.sides)
    expect(tray).toBe(signTray(other.sides))
    expect(signPrint.attributes.position.count).toEqual(4)
    tray.computeBoundingBox()
    const back = tray.boundingBox!.min.z + signMount.trayCenter
    expect(back).toBeGreaterThan(signMount.postDiameter / 2)
    expect(signMount.bracketCenter - signMount.bracketDepth / 2).toBeLessThan(
        signMount.postDiameter / 2,
    )
    expect(signMount.bracketCenter + signMount.bracketDepth / 2).toBeGreaterThan(back)
    expect(tray.boundingBox!.max.z + signMount.trayCenter).toBeLessThan(signMount.print)
})
