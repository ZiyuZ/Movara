import { expect, test } from 'bun:test'
import type { EntitySnapshot } from '../src/generated'
import { pickupStatus } from '../src/shell/pickupStatus'

const bay = { x: 164, y: 107.25, z: 0 }
function driver(dx = 0, dy = 0, yaw = Math.PI) {
    return {
        id: 1,
        vehicle_model: 'D1',
        control_mode: 'ExternalControl',
        pose: { position: { ...bay, x: bay.x + dx, y: bay.y + dy }, yaw },
        speed: 0,
        service_target: bay,
    } as EntitySnapshot
}
function person(id = 12, waiting = true, boarding?: number) {
    return {
        id,
        pickup: { bay, heading: -Math.PI, waiting, boarding },
    } as EntitySnapshot
}
test('boarding guidance follows the right rear door and the passenger who actually boards', () => {
    const car = driver()
    const queue = [person(5, false), person(15), person(12)]
    expect(pickupStatus(car, queue)).toMatchObject({
        id: 12,
        state: 'At the curb',
        action: 'Open rear right',
    })
    car.doors = { fraction: [0, 0, 1, 0], requested: [false, false, true, false] }
    expect(pickupStatus(car, queue)?.action).toBe('Open rear right')
    car.doors.requested[3] = true
    expect(pickupStatus(car, queue)?.action).toBe('Keep door open')
    queue.push(person(30, false, car.id))
    expect(pickupStatus(car, queue)).toMatchObject({ id: 30, state: 'Passenger boarding' })
    car.boarded = 30
    expect(pickupStatus(car, [])).toMatchObject({
        id: 30,
        state: 'On board',
        action: 'Close doors to drive',
    })
    car.doors.requested[3] = false
    expect(pickupStatus(car, [])?.action).toBeUndefined()
})
test('drop-off directions give way to a real passenger after the rear door opens', () => {
    const car = driver(4)
    car.dropoff_bay = { ...car.pose, position: bay }
    expect(pickupStatus(car, [])).toEqual({
        state: 'Drop-off bay',
        action: 'Forward to bay',
        metres: '4.0',
    })
    car.pose.position.x = bay.x
    expect(pickupStatus(car, [])?.action).toBe('Open rear right')
    car.doors = { fraction: [0, 0, 0, 0.75], requested: [false, false, false, true] }
    expect(pickupStatus(car, [])?.action).toBe('Keep door open')
    car.alighted = 713
    const passenger = { id: 713 } as EntitySnapshot
    expect(pickupStatus(car, [passenger])).toEqual({
        id: 713,
        passenger,
        state: 'Passenger alighted',
        action: 'Close doors to drive',
    })
    expect(pickupStatus(car, [person()])?.action).toBe('Keep door open')
})
test('accurate alignment and stop prompts for an assigned bay on a westbound aisle', () => {
    const p = [person()]
    expect(pickupStatus(driver(20), p)).toMatchObject({ action: 'Forward to bay', metres: '20.0' })
    expect(pickupStatus(driver(-1.3), p)?.action).toBe('Past bay')
    expect(pickupStatus(driver(0, -0.49), p)?.action).toBe('Align with curb')
    expect(pickupStatus(driver(0, 0, 2.91), p)?.action).toBe('Align with curb')
    expect(pickupStatus({ ...driver(), speed: 0.03 }, p)?.action).toBe(
        'Stop before opening the door',
    )
    expect(pickupStatus(driver(1, 0.39), p)?.action).toBe('Open rear right')
    expect(pickupStatus({ ...driver(), control_mode: 'CoreRuleCruise' }, p)?.action).toBeUndefined()
})
test('no hints for another level, another bay or a person getting into a different vehicle', () => {
    const local = driver()
    expect(pickupStatus(driver(0, 0, 0), [person()])).toBeUndefined()
    expect(pickupStatus(driver(0, 18), [person()])).toBeUndefined()
    expect(pickupStatus(local, [person(2, false, 3)])).toBeUndefined()
    local.service_target = { ...bay, x: 124 }
    expect(pickupStatus(local, [person()])).toBeUndefined()
    local.service_target = undefined
    local.pose.position.z = 5.25
    expect(pickupStatus(local, [person()])).toBeUndefined()
})

test('the A10 matches the outbound display, directs both queues and tracks each door', () => {
    const bus = driver()
    const inbound = '83  联平路首末站'
    const outbound = '83  景园路停车场'
    bus.vehicle_model = 'HigerA10'
    bus.headsign = inbound
    const passenger = person()
    passenger.pickup!.bus_service = outbound
    expect(pickupStatus(driver(), [passenger])).toBeUndefined()
    expect(pickupStatus(bus, [passenger, person()])).toBeUndefined()
    bus.service_headsign = outbound
    expect(pickupStatus(bus, [passenger])).toMatchObject({
        id: 12,
        service: outbound,
        action: 'Open bus entrance',
    })
    bus.dropoff_bay = { ...bus.pose, position: bay }
    expect(pickupStatus(bus, [passenger])?.action).toBe('Open both bus doors')
    bus.doors = { fraction: [0, 1, 0, 0], requested: [false, true, false, false] }
    expect(pickupStatus(bus, [passenger])?.action).toBe('Open bus exit')
    bus.doors.requested[1] = false
    bus.doors.requested[3] = true
    expect(pickupStatus(bus, [passenger])?.action).toBe('Open bus entrance')
    bus.alighted = 11
    bus.doors.requested[1] = true
    expect(pickupStatus(bus, [passenger])?.action).toBe('Keep bus doors open')
    bus.boarded = 12
    expect(pickupStatus(bus, [])?.action).toBe('Close doors to drive')
})
