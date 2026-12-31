import { expect, test } from 'bun:test'
import { Vector3 } from 'three'
import { compactStrip, streetPaving, surfaces } from '../src/viewport/surfaces'
import type { NetworkView, Vec3 } from '../src/generated'

const straight = (y: number) => Array.from({ length: 33 }, (_, x) => ({ x, y, z: 0.02 * x }))

test('scene floors may replace 3D walkways without removing the map or street', () => {
    const road = {
        key: { road_id: 'plaza', lane_id: -1 }, kind: 'driving',
        inner_boundary: straight(0), outer_boundary: straight(-3), stations: straight(0).map(p => p.x),
    }
    const batch = (sidewalks: Vec3[][]) => surfaces({
        sidewalks, sidewalk_widths: [2], road_surfaces: [road], pavement_marks: [], road_markings: [],
    } as unknown as NetworkView, new Vector3())[0]
    const map = batch([straight(2)])
    const street = streetPaving(map, true)
    expect(street).toEqual(streetPaving(batch([])))
    expect(street.positions.length).toBeGreaterThan(0)
    expect(map.positions.length).toBeGreaterThan(street.positions.length)
    expect(streetPaving(map).positions).toBe(map.positions)
})

test('cycle symbols follow both grades and crossing dashes stay inside their lane', () => {
    for (const side of [-1, 1]) {
        const key = { road_id: 'grade', lane_id: side, section_index: 0 }
        const lane = {
            key, kind: 'biking', inner_boundary: straight(0), outer_boundary: straight(side * 2),
            stations: straight(0).map(p => p.x),
        }
        const view = { sidewalks: [], pavement_marks: [], road_surfaces: [lane], road_markings: [] }
        const marks = surfaces(view as unknown as NetworkView, new Vector3())[1].positions
        expect(marks.length).toBeGreaterThan(0)
        for (let i = 0; i < marks.length; i += 3)
            expect(Math.abs(marks[i + 1] - marks[i] * 0.02)).toBeLessThan(0.001)
        const crossing = {
            ...view, road_surfaces: [{ ...lane, is_junction_lane: true }],
            road_markings: [{
                key, kind: 'broken', width: 0.15, polyline: lane.outer_boundary,
                lines: [{ length: 2, space: 2, s_offset: 0, t_offset: 0, explicit: false }],
            }],
        }
        const paint = surfaces(crossing as unknown as NetworkView, new Vector3())[1].positions
        expect(paint.length).toBeGreaterThan(0)
        for (let i = 2; i < paint.length; i += 3)
            expect(-side * paint[i]).toBeLessThanOrEqual(2)
    }
})

test('continuous paving shares asphalt through shoulders, dividers, cycle strips and junction corners', () => {
    const a = straight(0)
    const lane = (kind: string, cycle_shoulder = false) => ({
        key: { road_id: '1', lane_id: -1 }, kind, cycle_shoulder,
        inner_boundary: a, outer_boundary: straight(-1.5), stations: a.map((p) => p.x),
    })
    const draw = (parts: ReturnType<typeof lane>[], corners = {}) => surfaces({
        pavement_marks: [], sidewalks: [], road_surfaces: parts, road_markings: [], junction_corners: corners,
    } as unknown as NetworkView, new Vector3())[0]
    const asphalt = draw([lane('driving')]).colors.slice(0, 3)
    const uniform = (colors: Float32Array) => {
        expect(colors.length).toBeGreaterThan(0)
        expect(colors.every((c, i) => c === asphalt[i % 3])).toBe(true)
    }
    for (const kind of ['shoulder', 'border']) uniform(draw([lane(kind)]).colors)
    for (const automatic of [true, false]) {
        const { colors } = draw([lane('biking', automatic)])
        // The narrow concrete gutter retains its own material.
        uniform(colors.slice(0, colors.length / 2))
        expect(colors.slice(-3)).not.toEqual(asphalt)
    }
    uniform(draw([], { crossing: [{ edge: a, shoulder: straight(0.5) }] }).colors)
})

test('an inner junction guide keeps the reference station pattern across offset changes', () => {
    const polyline = Array.from({ length: 9 }, (_, x) => ({ x, y: 0, z: 0 }))
    const draw = (stations: number[]) =>
        surfaces({
            pavement_marks: [], sidewalks: [], road_surfaces: [],
            road_markings: [{
                polyline, stations, width: 0.15, color: 'yellow', kind: 'broken',
                lines: [{ length: 2, space: 2, width: 0.15, s_offset: 0, t_offset: 0 }],
            }],
        } as unknown as NetworkView, new Vector3())[1].positions
    const endpoints = (stations: number[]) =>
        [...new Set(draw(stations).filter((_, i) => i % 3 === 0))].sort((a, b) => a - b)
    expect(endpoints(polyline.map(p => 99 + 2 * p.x))).toEqual([0, 1, 2, 3, 4, 5, 6, 7])
    expect(endpoints([0, 1, 2, 3, 4, 6, 8, 10, 12])).toEqual([0, 2, 4, 5, 6, 7])
})

test('the cycle shoulder and gutter share a seam and taper together without extra paint', () => {
    const inner = straight(0)
    const outer = straight(1.8).map(p => p.x < 4 ? { ...p, y: 1.8 * p.x / 4 } : p)
    const [ground, lines] = surfaces({
        pavement_marks: [], road_markings: [], sidewalks: [],
        road_surfaces: [{
            key: { lane_id: 2 }, kind: 'biking', cycle_shoulder: true,
            inner_boundary: inner, outer_boundary: outer,
        }],
    } as unknown as NetworkView, new Vector3())
    expect(lines.positions.length).toBe(0)
    const offsets = new Set<number>()
    for (let i = 0; i < ground.positions.length; i += 3) {
        const x = ground.positions[i], y = -ground.positions[i + 2]
        expect(ground.positions[i + 1]).toBeCloseTo(0.02 * x, 5)
        expect(y).toBeGreaterThanOrEqual(0)
        expect(y).toBeLessThanOrEqual(Math.min(1.8, 1.8 * x / 4) + 1e-6)
        if (x === 32) offsets.add(Math.round(y * 100))
    }
    expect([...offsets].sort((a, b) => a - b)).toEqual([0, 154, 180])
})

test('the two road edges can only skip identical translations on both sides', () => {
    const a = straight(0), b = straight(3.5)
    const [left, right] = compactStrip(a, b)
    expect(left.length).toBeLessThan(6)
    expect(left[0]).toBe(a[0])
    expect(right.at(-1)).toBe(b.at(-1))
    expect(right.map(p => p.x)).toEqual(left.map(p => p.x))
    for (const change of ['y', 'z'] as const) {
        const outer = straight(3.5)
        outer[13][change] += 0.001
        const [l, r] = compactStrip(a, outer)
        expect(l).toContain(a[13])
        expect(r).toContain(outer[13])
        expect(r).toContain(outer[12])
        expect(r).toContain(outer[14])
    }
})

test('explicit dashed paint keeps its phase, elevation and final fragment across a grade break', () => {
    const line = straight(0).map(({ x, y, z }) => ({ x, y, z: x <= 10 ? 0 : z - 0.2 }))
    const markings = (points: Vec3[]) => surfaces({
        pavement_marks: [], road_surfaces: [], sidewalks: [],
        road_markings: [{
            color: 'white', polyline: points,
            lines: [{ width: 0.15, s_offset: 1.25, t_offset: 0.2, length: 3, space: 3 }],
        }],
    } as unknown as NetworkView, new Vector3())[1].positions
    const p = markings(line)
    const painted = new Set<number>()
    for (let i = 0; i < p.length; i += 3) {
        painted.add(p[i])
        expect(p[i+1]).toBeCloseTo(0.02 * Math.max(0, p[i]-10), 6)
        expect(Math.abs(-p[i+2] - 0.2)).toBeCloseTo(0.075, 6)
    }
    const span = (s: number) => s <= 10 ? s : 10 + (s-10) / Math.hypot(1, 0.02)
    for (const endpoint of [1.25, 4.25, 7.25, 10, 10.25, 13.25, 16.25, 31.25]) {
        expect([...painted].some(v => Math.abs(v - span(endpoint)) < 0.00001)).toBeTrue()
    }
    expect(Math.max(...painted)).toBe(32)
})

test('a reversed footpath uses the same raised tactile surface and keeps a deck above it', () => {
    const inner = straight(0), outer = straight(1.8)
    const path = straight(0.9).reverse()
    const draw = (sidewalks: Vec3[][]) => surfaces({
        pavement_marks: [], road_markings: [],
        road_surfaces: [{key: {opposite: false}, kind:'sidewalk', inner_boundary:inner, outer_boundary:outer}],
        sidewalks, sidewalk_widths: sidewalks.map(()=>1.8),
    } as unknown as NetworkView, new Vector3())[0]
    const {positions, paving} = draw([path])
    expect(positions).toEqual(draw([]).positions)
    expect(positions.length).toBe(paving.length)
    let raised = 0
    for(let i=0;i<positions.length;i+=3) {
        if(!paving[i+2]) continue
        const y = positions[i+1] - positions[i]*.02
        const inGuide = Math.abs(paving[i+1]-.9)<.151
        if (inGuide) raised++
        expect(y).toBeCloseTo(inGuide ? .142 : .13, 5)
    }
    expect(raised).toBeGreaterThan(0)
    const deck = path.map(p=>({...p,z:p.z+6.4}))
    expect(draw([path,deck]).positions.length).toBeGreaterThan(positions.length)
})
