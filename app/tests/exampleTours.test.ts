import { expect, test } from 'bun:test'
import type { DoorState, Viewpoint } from '../src/generated'
import { articleLink, linkedExample, samplePath, harborAvenue, mapExamples, samples } from '../src/lib/examples'
import { dusartplein, hasTourViews, shotEnded, tourVehicle } from '../src/lib/exampleTour'
import { destination } from '../src/shell/projectDestination'

test('entry links select exactly one bundled sample, never an arbitrary package', () => {
    for (const example of samples) {
        expect(linkedExample(new URLSearchParams({ sample: example.file }))).toBe(example)
    }
    for (const params of [
        '', 'sample=unknown', 'sample=Hasselt&sample=HarborAvenue',
        'sample=../Hasselt', 'sample=https://example.com/a.zip', 'sample=hasselt',
    ]) expect(linkedExample(new URLSearchParams(params))).toBeUndefined()
    expect(samplePath(harborAvenue)).toBe('assets/maps/HarborAvenue.movara.json')
    const item = linkedExample(new URLSearchParams('sample=Hasselt&tour=1'))!
    expect(samplePath(item)).toBe('assets/maps/Hasselt.movara.zip')
    expect(item.tour).toBe(dusartplein)
    expect(item.article).toBe('hasselt')
    expect(item.archive?.pathname).toEndWith('/assets/maps/Hasselt.movara.zip')
    expect(mapExamples).not.toContain(item)
    expect(mapExamples.every(sample => samplePath(sample).endsWith('.movara.json'))).toBe(true)
    expect(articleLink(item, 'zh')).toBe('../docs/zh/scenes/hasselt.html?lang=zh')
    expect(articleLink(item, 'en')).toBe('../docs/en/scenes/hasselt.html?lang=en')
    expect(articleLink(harborAvenue, 'en')).toBeUndefined()
})

test('tour is opt-in, while explicit cameras and routes take priority', () => {
    const request = (p: string) => destination(new URLSearchParams('sample=Hasselt&' + p))
    expect(request('tour=1&lang=en')).toEqual({ kind: 'tour' })
    expect(request('tour=1&route=20a')).toEqual({ kind: 'route', name: '20a' })
    expect(request('tour=1&view=desk')).toEqual({ kind: 'view', name: 'desk' })
    for (const p of ['', 'tour=0', 'tour=true', 'tour=1&tour=1', 'view=a&route=b&tour=1'])
        expect(request(p)).toBeUndefined()
})

test('the tour validates all named cameras and follows the nearest scheduled service', () => {
    const cameras = dusartplein.shots.flatMap(s => 'camera' in s ? [{ name: s.camera } as Viewpoint] : [])
    expect(hasTourViews(dusartplein, cameras.reverse())).toBe(true)
    expect(hasTourViews(dusartplein, cameras.slice(1))).toBe(false)
    expect(hasTourViews(dusartplein, [...cameras, cameras[0]])).toBe(false)
    const vehicle = (id: number, x: number, headsign = dusartplein.headsign) => ({
        id, headsign, motion_status: 'Active' as const,
        pose: { position: { x, y: 20, z: 0 }, yaw: 0, pitch: 0, roll: 0 },
        service_target: { x: 10, y: 20, z: 0 },
    })
    const buses = [vehicle(12, 10, '45'), vehicle(9, 51), vehicle(77, -8)]
    expect(tourVehicle(dusartplein, buses)).toBe(77)
    expect(tourVehicle(dusartplein, buses.reverse())).toBe(77)
    expect(tourVehicle(dusartplein, [vehicle(11, 0, '45')])).toBeUndefined()
})

test('the approach waits for open doors, the departure for movement, both are bounded', () => {
    const arrival = dusartplein.shots.find(s => s.until === 'opens')!
    const stop = dusartplein.shots.find(s => s.until === 'departs')!
    const doors: DoorState = { fraction: [0, 0, 0, 0.4], requested: [false, true, false, true] }
    const pose = { position: { x: 0, y: 0, z: 0 }, yaw: 0, pitch: 0, roll: 0 }
    const open = { pose, speed: 0, doors }
    expect(shotEnded(arrival, 9, { pose, speed: 0 })).toBe(false)
    expect(shotEnded(arrival, 9, open)).toBe(false)
    doors.fraction[1] = 0.4
    expect(shotEnded(arrival, 9, open)).toBe(true)
    expect(shotEnded(stop, 5, open)).toBe(false)
    expect(shotEnded(stop, 5, { pose, speed: 0.1 })).toBe(false)
    expect(shotEnded(stop, 5, { pose, speed: 1 })).toBe(true)
    expect(shotEnded(stop, stop.seconds, open)).toBe(true)
})

test('the handoff waits for the straight N702 segment beyond the turn', () => {
    const final = dusartplein.shots.at(-1)!
    const bus = (x: number, y: number) => ({
        speed: 9, pose: { position: { x, y, z: -1 }, yaw: 0.4, pitch: 0, roll: 0 },
    })
    expect(shotEnded(final, 9, bus(92.1, 168.8))).toBe(false)
    expect(shotEnded(final, 11, bus(170, 214))).toBe(true)
    expect(shotEnded(final, final.seconds, bus(182, 218))).toBe(true)
})
