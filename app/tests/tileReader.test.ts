import { expect, test } from 'bun:test'
import { tileReader } from '../src/viewport/sceneTiles'

test('distant revisits decode resident files and evict by byte size and last use', async () => {
    const reads: string[] = []
    const make = () => tileReader(
        async (path) => {
            reads.push(path)
            return new ArrayBuffer(path.length)
        },
        async (_, __, bytes) => ({ bytes }),
        4,
    )
    const read = make()
    const { signal } = new AbortController()
    const first = await read('aa', signal)
    await read('bb', signal)
    const again = await read('aa', signal)
    expect(first).not.toBe(again)
    expect(first.bytes).toBe(again.bytes)
    for (const key of ['c', 'aa', 'large', 'large', 'aa', 'bb']) await read(key, signal)
    expect(reads).toEqual(['aa', 'bb', 'c', 'large', 'large', 'bb'])
    expect((await make()('aa', signal)).bytes).not.toBe(first.bytes)
})

test('discard malformed GLBs but retain completed downloads across camera changes', async () => {
    let count = 0
    const controller = new AbortController()
    const read = tileReader(
        async () => new ArrayBuffer(++count),
        async (_, signal, bytes) => {
            if (bytes.byteLength === 1) throw Error('invalid')
            if (signal === controller.signal) controller.abort()
            signal.throwIfAborted()
            return bytes.byteLength
        },
        20,
    )
    const { signal } = new AbortController()
    await expect(read('a', signal)).rejects.toThrow('invalid')
    await expect(read('a', controller.signal)).rejects.toThrow()
    expect(await read('a', signal)).toBe(2)
    await expect(read('b', controller.signal)).rejects.toThrow()
    expect(count).toBe(2)
})
