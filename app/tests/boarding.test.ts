import { expect, test } from 'bun:test'
import type { DoorState, EntitySnapshot, Frame } from '../src/generated'
import { boardings, recordBoarding } from '../src/store/boarding'
import { boardingPose } from '../src/viewport/boarding'

function exchange() {
    const doors: DoorState = { requested: [false, true, false, true], fraction: [0, 1, 0, 1] }
    const bus = {
        id: 8, vehicle_model: 'HigerA10', doors, speed: 0,
        headsign: '20a', footprint: { Rectangle: { length: 10.49, width: 2.55 } },
        pose: { position: { x: 0, y: 0, z: 3 }, yaw: 0, pitch: 0, roll: 0 },
    } as EntitySnapshot
    const passenger = {
        id: 58, speed: 0, curb_fraction: 1,
        footprint: { Circle: { radius: 0.35 } },
        pose: { position: { x: 4.302, y: -1.735, z: 3 }, yaw: Math.PI * 0.5, pitch: 0, roll: 0 },
        pickup: { boarding: bus.id, bus_service: '20a' },
    } as EntitySnapshot
    const frame = { snapshot: { entities: [bus, passenger] }, sim_time: 9 } as Frame
    return { frame, bus, passenger }
}

test('the boarding walk uses the open front door, preserves the gait and turns down the aisle', () => {
    const { frame, passenger } = exchange()
    const original = JSON.stringify(frame)
    recordBoarding(frame, undefined, passenger, 8.4)
    const step = boardings(frame)![0]
    const start = boardingPose(step, 9)
    expect(start.actor.pose.position).toEqual(passenger.pose.position)
    expect(start.travel).toBe(8.4)
    const crossing = boardingPose(step, 9.48)
    expect(crossing.actor.pose.position.y).toBeCloseTo(-1.22)
    expect(crossing.actor.pose.position.z).toBeGreaterThan(3.13)
    const inside = boardingPose(step, 9.8)
    expect(inside.actor.pose.position.z).toBeCloseTo(3.31)
    expect(inside.actor.pose.position.y).toBeGreaterThan(-1)
    expect(inside.actor.curb_fraction).toBe(0)
    expect(inside.travel).toBeGreaterThan(8.4 + 0.9)
    const turn = boardingPose(step, 10.9)
    expect(turn.actor.pose.yaw).toBeCloseTo(Math.PI)
    expect(turn.actor.pose.position.x).toBeLessThan(3.7)
    expect(boardingPose(step, 9.48)).toEqual(crossing)
    expect(JSON.stringify(frame)).toBe(original)
})

test('no motion through a closed or moving door, from the queue, or for a different bus', () => {
    const changes: Array<(bus: EntitySnapshot, person: EntitySnapshot) => void> = [
        b => { b.doors!.fraction[1] = 0.75 },
        b => { b.doors!.requested[1] = false },
        b => { b.speed = 0.5 },
        b => { b.headsign = '45' },
        b => { b.vehicle_model = 'Model3' },
        (b, p) => { p.speed = 1 },
        (b, p) => { p.pose.position.y -= 1 },
        (b, p) => { p.pickup!.boarding = 12 },
        (b, p) => { delete p.pickup!.bus_service },
    ]
    for (const change of changes) {
        const { frame, bus, passenger } = exchange()
        change(bus, passenger)
        recordBoarding(frame, undefined, passenger, 0)
        expect(boardings(frame)).toBeUndefined()
    }
})

test('the cabin continuation requires confirmation, expires, and never leaks to a new run', () => {
    const { frame, bus, passenger } = exchange()
    recordBoarding(frame, undefined, passenger, 5)
    function continueAt(t: number, id: number, prev?: Frame) {
        const vehicle = { ...bus, boarded: id }
        const after = { sim_time: t, snapshot: { entities: [vehicle] } } as Frame
        recordBoarding(after, prev, vehicle, 0)
        return boardings(after)?.[0]
    }
    expect(continueAt(10, 58, frame)).toBe(boardings(frame)![0])
    expect(continueAt(10, 75, frame)).toBeUndefined()
    expect(continueAt(11, 58, frame)).toBeUndefined()
    expect(continueAt(10, 58)).toBeUndefined()
})
