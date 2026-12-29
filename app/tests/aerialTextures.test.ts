import { expect, test } from 'bun:test'
import { Texture } from 'three'
import { aerialFrame } from '../src/lib/orthophoto'
import { aerialTextures } from '../src/viewport/aerialTextures'

test('north-up imagery projects onto the local plane even with a displaced origin', () => {
    const frame = aerialFrame({ bounds: [1200, -530, 1700, -250] }, { x: 1330, z: 325 })
    const uv = (x: number, z: number) =>
        [(x + frame.x) / frame.width, (frame.y - z) / frame.height]
    expect(uv(-130, 205)).toEqual([0, 0])
    expect(uv(370, -75)).toEqual([1, 1])
    expect(uv(120, 65)).toEqual([0.5, 0.5])
    expect(frame.fade).toBe(35)
})

test('switching cameras shares the overview until both views release it', async () => {
    let loads = 0, closed = 0, disposed = 0
    const acquire = aerialTextures(async () => {
        loads++
        const image = new Texture({ close() { closed++ } } as ImageBitmap)
        image.addEventListener('dispose', () => disposed++)
        return image
    })
    const map = acquire('first/aerial.webp')
    const street = acquire('first/aerial.webp')
    expect(await map.ready).toBe(await street.ready)
    map.release()
    map.release()
    await Promise.resolve()
    expect([loads, closed, disposed]).toEqual([1, 0, 0])
    street.release()
    await Promise.resolve()
    expect([loads, closed, disposed]).toEqual([1, 1, 1])
})

test('failed and cancelled requests do not evict a newer load for the same path', async () => {
    let calls = 0
    const acquire = aerialTextures(async (_, signal) => {
        calls++
        if (calls === 1) throw Error('missing')
        await Promise.resolve()
        signal.throwIfAborted()
        return new Texture({ close() {} } as ImageBitmap)
    })
    const failed = acquire('image')
    await expect(failed.ready).rejects.toThrow('missing')
    const old = acquire('image')
    old.release()
    const retry = acquire('image')
    failed.release()
    await expect(old.ready).rejects.toThrow()
    const shared = acquire('image')
    expect(await retry.ready).toBe(await shared.ready)
    retry.release()
    shared.release()
    expect(calls).toBe(3)
})
