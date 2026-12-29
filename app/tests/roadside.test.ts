import { expect, test } from 'bun:test'
import { Group, Object3D } from 'three'
import type { DoorState, EntitySnapshot, JunctionSignalSnapshot, Pose3 } from '../src/generated'
import { bayApproaches, bayVehicles, bayStatus } from '../src/viewport/pickupBoard'
import { lampSeconds, digitMask } from '../src/viewport/signalCountdown'
import { doorRig } from '../src/viewport/vehicleDoors'
import { positionOnRoute, prepareRoute } from '../src/shell/driveGuide'

function car(id: number, x: number): EntitySnapshot {
    return {
        id,
        kind: 'BackgroundVehicle',
        motion_status: 'Active',
        pose: { position: { x, y: 1 } },
        speed: 0,
        linear_velocity: { x: 0, y: 0 },
        acceleration: { x: 0, y: 0 },
    } as EntitySnapshot
}
const state: DoorState = { requested: [false, false, false, true], fraction: [0, 0, 0, 1] }

test('gate signs use the assignment and cannot announce a different stop while driving past it', () => {
    const spec = {
        length: 18,
        width: 3.5,
        yaw: Math.PI,
        approach: [20, -5, 90, 40] as [number, number, number, number],
        bays: [
            ['A1', -30, 1],
            ['A2', 0, 1],
            ['B1', -30, 20],
        ] as [string, number, number][],
    }
    const first = car(19, 45),
        far = car(23, 65),
        outside = car(25, 106)
    const assigned = { x: -30, y: 1, z: 0 }
    for (const a of [first, far, outside]) a.service_target = assigned
    const arrivals = bayApproaches(spec, [outside, first, car(9, 26), far])
    expect(arrivals.size).toBe(1)
    expect(arrivals.get(0)?.id).toBe(first.id)
    expect(bayApproaches(spec, [outside]).size).toBe(0)
    first.pose.position.x = 0
    expect(bayVehicles(spec, [first]).size).toBe(0)
    first.pose.position.x = -29
    first.doors = state
    expect(bayVehicles(spec, [first]).get(0)?.status).toBe('boarding')
})

test('a boarding car takes precedence in one bay only, ignoring adjacent lanes', () => {
    const first = car(9, 0)
    const pickup = car(10, 3)
    pickup.doors = state
    const through = car(11, 10)
    through.pose.position.y = 5
    const spec = {
        length: 16,
        width: 3.5,
        yaw: 0,
        bays: [
            ['A1', 0, 1],
            ['A2', 10, 1],
        ] as [string, number, number][],
    }
    const occupants = bayVehicles(spec, [through, pickup, first])
    expect(occupants.size).toBe(1)
    expect(occupants.get(0)?.actor.id).toBe(10)
    expect(occupants.get(0)?.status).toBe('boarding')
    expect(bayStatus(first)).toBe('waiting')
    through.speed = 3
    through.linear_velocity.x = -3
    expect(bayStatus(through)).toBe('passing')
    through.acceleration.x = -1
    expect(bayStatus(through)).toBe('departing')
    through.acceleration.x = 1
    expect(bayStatus(through)).toBe('arriving')
})

test('independent swing, sliding and plug joints return to their bind pose', () => {
    const root = new Group()
    const hinge = new Object3D(),
        panel = new Object3D(),
        plug = new Object3D()
    hinge.rotation.y = 0.12
    hinge.userData.movaraDoor = { slot: 'FrontLeft', kind: 'swing', angle: -1.1 }
    panel.position.x = 2
    panel.userData.movaraDoor = { slot: 'RearRight', kind: 'slide', offset: [-1, 0, 0.16] }
    plug.userData.movaraDoor = { slot: 'FrontRight', kind: 'plug', offset: [0.62, 0, 0.2] }
    root.add(hinge, panel, plug)
    const apply = doorRig(root)!
    apply(state)
    expect(hinge.rotation.y).toBeCloseTo(0.12)
    expect(panel.position.toArray()).toEqual([1, 0, 0.16])
    apply({ ...state, fraction: [1, 0.2, 0, 0] })
    expect(hinge.rotation.y).toBeCloseTo(-0.98)
    expect(plug.position.z).toBeGreaterThan(0)
    expect(plug.position.x).toBe(0)
    apply()
    expect(panel.position.toArray()).toEqual([2, 0, 0])
    expect(plug.position.length()).toBe(0)
    expect(hinge.rotation.y).toBeCloseTo(0.12)
})

test('red counts remaining greens, yellows and clearances in the programmed order', () => {
    const j = {
        phase: 'NorthSouthGreen',
        phasing_scheme: 'ProtectedLeft',
        override_mode: 'Auto',
        remaining_s: 2.1,
        timing: {
            ns_green_s: 23,
            ns_left_green_s: 10,
            ew_green_s: 37,
            ew_left_green_s: 12,
            yellow_s: 3,
            all_red_s: 1.5,
        },
    } as JunctionSignalSnapshot
    expect(lampSeconds(j, 'NorthSouth', false, 'Green')).toBe(3)
    j.timing.countdown = false
    expect(lampSeconds(j, 'NorthSouth', false, 'Green')).toBeUndefined()
    j.timing.countdown = true
    expect(lampSeconds(j, 'NorthSouth', true, 'Red')).toBe(7)
    expect(lampSeconds(j, 'EastWest', false, 'Red')).toBe(22)
    j.timing.phase_order = [
        'EastWestLeftGreen',
        'NorthSouthGreen',
        'EastWestGreen',
        'NorthSouthLeftGreen',
    ]
    expect(lampSeconds(j, 'EastWest', false, 'Red')).toBe(7)
    j.phase = 'AllRedToEastWest'
    j.remaining_s = 1.000000000005
    expect(lampSeconds(j, 'EastWest', false, 'Red')).toBe(1)
    j.remaining_s = 145
    expect(lampSeconds(j, 'EastWest', false, 'Red')).toBeUndefined()
    j.override_mode = 'HoldAllRed'
    j.remaining_s = 4
    expect(lampSeconds(j, 'EastWest', false, 'Red')).toBeUndefined()
    expect(digitMask(8)).toBe((0x3f << 7) | 0x7f)
    expect(digitMask()).toBe(0)
})

test('a short common segment on a loop keeps the current visit and bearing', () => {
    const route = prepareRoute({
        points: [
            [0, 0],
            [50, 0],
            [50, 50],
            [-50, 50],
            [-50, 0],
            [30, 0],
        ],
        cues: [
            { at_m: 45, action: 'left', label: 'east' },
            { at_m: 330, action: 'finish', label: 'finish' },
        ],
    })
    const p = { position: { x: 28, y: 1, z: 0 }, yaw: 0, roll: 0, pitch: 0 } as Pose3
    const start = positionOnRoute(route, p, 24)
    expect(start.progress).toBeCloseTo(28)
    expect(start.cue?.action).toBe('left')
    expect(start.done).toBe(false)
    const end = positionOnRoute(route, p, 325)
    expect(end.progress).toBeCloseTo(328)
    expect(end.done).toBe(true)
    expect(positionOnRoute(route, { ...p, yaw: Math.PI }, 24).off).toBe(true)
})
