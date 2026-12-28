import { expect, test } from 'bun:test'
import type { NetworkView, RoadSurface } from '../src/generated'
import { curbBay } from '../src/traffic/pickupBay'

const gate = { key: { road_id: 'plaza', section_index: 0, lane_id: 0 }, x: 165, y: 113.67 }
function path(y: number, z = 0) {
    return [190, 170, 165, 164, 162, 112].map((x) => ({ x, y, z }))
}
function aisle(road_id: string, lane_id: number, y: number, z = 0): RoadSurface {
    return {
        key: { road_id, lane_id, section_index: 0 },
        kind: 'driving',
        is_junction_lane: false,
        junction_id: null,
        stations: [0, 20, 25, 26, 28, 78],
        inner_boundary: path(y - 1.75, z),
        outer_boundary: path(y + 1.75, z),
    }
}
test('a gate at B2 finds the curb, one metre ahead, even across sample boundaries', () => {
    const view = {
        road_surfaces: [
            aisle('67', -1, 103.75),
            aisle('67', -2, 107.25),
            aisle('upper', -1, 109, 5),
            aisle('18@2', -2, 125.25),
        ],
        plaza_walks: [path(113.67)],
    } as NetworkView
    expect(curbBay(view, gate)).toEqual({
        key: { road_id: '67', lane_id: -2, section_index: 0 },
        x: 164,
        y: 107.25,
    })
    expect(curbBay(view, { ...gate, x: 136.3 })?.x).toBeCloseTo(135.3)
    expect(curbBay(view, { ...gate, key: { ...gate.key, road_id: '67' } })).toBeUndefined()
})
test('a gate on the wrong side of traffic cannot send a passenger across a road', () => {
    const opposite = aisle('68', 1, 107)
    const view = { road_surfaces: [opposite], plaza_walks: [path(113.67)] } as NetworkView
    expect(curbBay(view, gate)).toBeUndefined()
    opposite.is_junction_lane = true
    opposite.key.lane_id = -1
    expect(curbBay(view, gate)).toBeUndefined()
})

test('only a guide meeting a refuge crossing can use a narrow island', () => {
    const view = {
        road_surfaces: [aisle('1@8', -3, 9.65)],
        plaza_walks: [path(11.9)],
    } as NetworkView
    const stop = { ...gate, y: 11.9 }
    expect(curbBay(view, stop)).toBeUndefined()
    view.crosswalks = [
        {
            owner: 'refuge',
            center: { x: 112, y: 15.9, z: 0 },
            heading: Math.PI / 2,
            length: 6.8,
        } as NetworkView['crosswalks'][number],
    ]
    expect(curbBay(view, stop)?.x).toBeCloseTo(164)
    view.crosswalks[0].center.z = 5
    expect(curbBay(view, stop)).toBeUndefined()
})

test('front and middle gates snap to the same A10 bay on either side of a loop', () => {
    for (const sign of [1, -1]) {
        const y = gate.y - sign * 4.2
        const view = {
            road_surfaces: [aisle('62', -sign, y)],
            plaza_walks: [path(gate.y)],
        } as NetworkView
        const front = { ...gate, x: 165 - sign * 4.302 }
        const middle = { ...gate, x: 165 + sign * 0.662 }
        expect(curbBay(view, front, 'front')?.x).toBeCloseTo(165)
        expect(curbBay(view, middle, 'middle')?.x).toBeCloseTo(165)
    }
})
