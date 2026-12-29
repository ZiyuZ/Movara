import { expect, test } from 'bun:test'
import { VehicleTemplates } from '../src/viewport/vehicleTemplates'

const fixture = () => {
    type Asset = { name: string; size: number }
    const disposed: string[] = []
    let reads = 0
    const pool = new VehicleTemplates<Asset>(10, 2, a => a.size, a => disposed.push(a.name))
    const get = (name: string, size = 4, key: string | File = name) =>
        pool.acquire(key, async () => {
            reads++
            return { name, size }
        })
    return { pool, get, disposed, reads: () => reads }
}

test('concurrent views and a new panel reuse the same decoded vehicle', async () => {
    const { pool, get, reads, disposed } = fixture()
    const a = get('a'), b = get('a')
    a.release()
    const model = await b.ready
    expect(await a.ready).toBe(model)
    expect(pool.idleBytes).toBe(0)
    b.release()
    b.release()
    expect(pool.idleBytes).toBe(4)
    const cached = pool.borrow('a')!
    expect(cached.model).toBe(model)
    const c = cached.lease
    expect(await c.ready).toBe(model)
    expect(pool.idleBytes).toBe(0)
    expect(reads()).toBe(1)
    c.release()
    expect(disposed).toEqual([])
})

test('LRU respects idle memory and entry limits, never disposing a visible rig', async () => {
    const { pool, get, disposed } = fixture()
    const active = get('visible', 12)
    await active.ready
    for (const name of ['a', 'b', 'a', 'c', 'd']) {
        const asset = get(name, name === 'd' ? 9 : 3)
        await asset.ready
        asset.release()
        expect(pool.idleBytes).toBeLessThanOrEqual(10)
    }
    expect(disposed).toEqual(['b', 'a', 'c'])
    active.release()
    expect(disposed).toEqual(['b', 'a', 'c', 'visible'])
    expect(pool.idleBytes).toBe(9)
})

test('a cancelled late decode cannot replace a retry, a failed decode does not poison the key', async () => {
    const { pool, get, disposed } = fixture()
    const pending = Promise.withResolvers<{ name: string; size: number }>()
    const old = pool.acquire('a', () => pending.promise)
    await Promise.resolve()
    old.release()
    const fresh = get('a')
    pending.resolve({ name: 'late', size: 2 })
    await expect(old.ready).rejects.toThrow()
    expect(disposed).toEqual(['late'])
    expect(await get('a').ready).toBe(await fresh.ready)
    const bad = pool.acquire('b', async () => { throw Error('missing') })
    await expect(bad.ready).rejects.toThrow('missing')
    bad.release()
    expect((await get('b').ready).name).toBe('b')
})

test('project overrides and same-named local vehicles never alias', async () => {
    const { get, reads } = fixture()
    const local = new File(['one'], 'Taxi.glb')
    for (const key of [local, local, new File(['two'], 'Taxi.glb'),
        'packages/1/dynamic/vehicles/Taxi.glb', 'packages/2/dynamic/vehicles/Taxi.glb']) {
        const lease = get('Taxi', 3, key)
        await lease.ready
        lease.release()
    }
    expect(reads()).toBe(4)
})
