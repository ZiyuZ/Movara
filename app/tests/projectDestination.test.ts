import { expect, test } from 'bun:test'
import { destination, namedIndex } from '../src/shell/projectDestination'

test('project links select a single named route or camera without accepting a path', () => {
    for (const kind of ['route', 'view']) {
        const name = '西河 · A+B 接驳'
        const link = new URL('http://localhost/?local=RiverPark')
        link.searchParams.set(kind, name)
        expect(destination(new URL(link.href).searchParams)).toEqual({ kind, name })
    }
    for (const query of ['', 'path=/tmp/test', 'route=', 'view=a&view=b', 'route=a&view=b']) {
        expect(destination(new URLSearchParams(query))).toBeUndefined()
    }
})

test('links survive reordering and reject missing, partial and ambiguous names', () => {
    const plans = [{ name: 'East' }, { name: 'East bridge' }]
    expect(namedIndex(plans, 'East bridge')).toBe(1)
    expect(namedIndex(plans.reverse(), 'East bridge')).toBe(0)
    expect(namedIndex(plans, 'bridge')).toBe(-1)
    expect(namedIndex(plans, '0')).toBe(-1)
    expect(namedIndex([...plans, plans[0]], 'East bridge')).toBe(-1)
    expect(namedIndex(undefined, 'East bridge')).toBe(-1)
})
