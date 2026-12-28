import { expect, test } from 'bun:test'
import { BufferGeometry, Float32BufferAttribute, Uint16BufferAttribute } from 'three'
import { personLevel, shareVertices } from '../src/viewport/personDetail'

test('distant actors keep the source UVs, skeleton weights and shoe indices', () => {
    const g = new BufferGeometry()
        .setAttribute('position', new Float32BufferAttribute(new Float32Array(12), 3))
        .setAttribute('uv', new Float32BufferAttribute(new Float32Array(8), 2))
        .setAttribute('skinIndex', new Uint16BufferAttribute(new Uint16Array(16), 4))
        .setAttribute('skinWeight', new Float32BufferAttribute(new Float32Array(16), 4))
        .setIndex([0, 1, 2, 1, 3, 2])
    const far = shareVertices(g, new Uint32Array([0, 1, 3]))
    for (const [key, a] of Object.entries(g.attributes)) expect(far.attributes[key]).toBe(a)
    expect(far.index?.count).toBe(3)
    expect(far.index?.getX(2)).toBe(3)
    expect(g.index?.count).toBe(6)
    far.dispose()
})

test('walking and seated mesh transitions have a stable overlap', () => {
    for (const enclosed of [true, false]) {
        const scale = enclosed ? 0.5 : 1
        const level = (d: number, previous: number) => personLevel((d * scale) ** 2, previous, enclosed)
        expect(level(28, 0)).toBe(1)
        expect(level(23, 1)).toBe(1)
        expect(level(23, 0)).toBe(0)
        expect(level(52, 2)).toBe(2)
        expect(level(52, 1)).toBe(1)
        expect(level(65, 0)).toBe(2)
        expect(level(5, 2)).toBe(0)
    }
})
