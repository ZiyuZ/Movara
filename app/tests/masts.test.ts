import { expect, test } from 'bun:test'
import { Vector3 } from 'three'
import type { NetworkView, SignalMarker3D } from '../src/generated'
import { cycleHeads, mastSite, poleSites } from '../src/viewport/signalSites'

const key = (id: number) => ({ road_id: 'A', section_index: 0, lane_id: id })
const junction = { x: 30, y: 5, z: 0 }
function fixture() {
    const s = {
        heading: 0,
        dynamic: true,
        z_offset: 0,
        position: { x: 0, y: 0, z: 0 },
        approach_lanes: [{ key: key(-1) }, { key: key(-2) }],
        lane_indices: [31, 32, 33],
    } as SignalMarker3D
    return { s, id: 4, p: new Vector3(-20, 0, 0) }
}

test('end of a T uses a transverse curb and keeps heads over the two entering lanes', () => {
    const f = fixture()
    const mount: ReturnType<typeof poleSites> = (p, options) =>
        options?.placement === 'curb' && options.heading === undefined ? p : undefined
    expect(mastSite(f, junction, [f], mount)).toBeUndefined()
    const mast = mastSite(f, junction, [f], mount, { country: 'CN' })
    expect(mast?.site.x).toBeCloseTo(35.1)
    expect(mast?.suspension).toBe(0)
})

test('only the direction crossing underneath a matched bridge gets a suspended light bank', () => {
    const f = fixture()
    const testSite = (x: number, angle: number, height: number) =>
        mastSite(f, junction, [f], () => undefined, { underpasses: [[x, 5, angle, height]] })
    const mast = testSite(30, Math.PI * 0.46, 10.85)
    expect(mast?.site.x).toBeCloseTo(10)
    expect(mast?.suspension).toBeCloseTo(10.85)
    expect(testSite(30, 0, 10)).toBeUndefined()
    expect(testSite(50, Math.PI / 2, 10)).toBeUndefined()
    expect(testSite(30, Math.PI / 2, 6)).toBeUndefined()
})

test('a cycle head requires a bound extra lane on this side of this section', () => {
    const find = cycleHeads({
        road_surfaces: [
            { key: key(-4), kind: 'biking' },
            { key: key(4), kind: 'biking' },
            { key: key(-8), kind: 'bicycle', is_junction_lane: true },
        ],
    } as NetworkView)
    const { s } = fixture()
    expect(find(s)).toEqual(key(-4))
    expect(find({ ...s, lane_indices: [31, 32] })).toBeUndefined()
    expect(find({ ...s, dynamic: false })).toBeUndefined()
})

test('a compiled mast uses the same point in the recentered viewport and the driver model', () => {
    const f = fixture()
    f.p.set(-20, -1.2, 12)
    f.s.mast = {
        position: { x: 55, y: -9, z: 0.13 },
        head_height: 6.05,
        suspension: 0,
        repeater: { x: -1.5, y: -9, z: 0.13 },
    }
    const mast = mastSite(f, junction, [f], () => {
        throw new Error('a surveyed support must not be moved to the next available kerb')
    })
    expect(mast?.site.x).toBe(35)
    expect(mast?.site.z).toBe(21)
    expect(mast!.site.y + f.s.mast.head_height).toBeCloseTo(4.98)
    expect(mast?.repeater?.x).toBeCloseTo(-21.5)
    expect(mast?.repeater?.z).toBeCloseTo(21)
    expect(mast?.repeater?.y).toBeCloseTo(-1.07)
})

test('a narrow splitter fits an explicitly placed sign, not a traffic light', () => {
    const edge = (y: number) => [-10, 10].map((x) => ({ x, y, z: 0 }))
    const view = {
        road_surfaces: [-1, 1].map((side) => ({
            kind: 'driving',
            key: key(side),
            inner_boundary: edge(3.9 * side),
            outer_boundary: edge(0.4 * side),
        })),
        signals: [],
    } as unknown as NetworkView
    const mount = poleSites(view, new Vector3())
    const origin = new Vector3()
    expect(mount(origin)).toBeUndefined()
    expect(mount(new Vector3(0, 0, 0.1), { placement: 'sign' })).toBeUndefined()
    expect(mount(origin, { placement: 'sign' })).toBe(origin)
    expect(mount(origin, { placement: 'sign' })).toBeUndefined()
})
