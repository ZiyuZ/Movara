import type { EntitySnapshot, Frame } from '@/generated'

// The physics body stops outside the doorway to avoid a collision with the
// bus. Keep the final stride with the recording, not a wall-clock animation.
// A frame may contain several different door cycles, each with its own rider.
export interface Boarding {
    passenger: EntitySnapshot
    bus: EntitySnapshot
    start: number
    travel: number
}

const steps = new WeakMap<Frame, Boarding[]>()

export function boardings(frame: Frame): readonly Boarding[] | undefined {
    return steps.get(frame)
}

export function recordBoarding(
    frame: Frame,
    previous: Frame | undefined,
    e: EntitySnapshot,
    travel: number,
) {
    const prior = previous && steps.get(previous)
    const assigned = e.pickup?.boarding
    let step: Boarding
    if (assigned != null && e.pickup?.bus_service && e.speed === 0) {
        const bus = frame.snapshot.entities.find(v => v.id === assigned)
        if (
            bus?.vehicle_model !== 'HigerA10' ||
            bus.headsign !== e.pickup.bus_service ||
            !bus.doors?.requested[1] ||
            bus.doors.fraction[1] < 0.95 ||
            Math.abs(bus.speed) > 0.04 ||
            !('Rectangle' in bus.footprint) ||
            !('Circle' in e.footprint)
        ) return
        // A passenger can also briefly stop to turn towards the vehicle.
        // Only step off the kerb once aligned with the open front door.
        const { position, yaw } = bus.pose
        const x = e.pose.position.x - position.x, y = e.pose.position.y - position.y
        const along = x * Math.cos(yaw) + y * Math.sin(yaw)
        const right = x * Math.sin(yaw) - y * Math.cos(yaw)
        // Use the same approach clearance as Visit::door in pedestrians/pickup.rs.
        const gate = bus.footprint.Rectangle.width / 2 + e.footprint.Circle.radius + 0.11
        if (Math.abs(along - 4.302) > 0.06 || Math.abs(right - gate) > 0.06) return
        step = prior?.find(p => p.passenger.id === e.id && p.bus.id === assigned) ??
            { passenger: e, bus, start: frame.sim_time, travel }
    } else if (e.boarded != null && prior) {
        // After the pedestrian leaves the street, finish the turn into the
        // aisle only if the simulation confirmed this exact transfer.
        const entry = prior.find(p => p.passenger.id === e.boarded && p.bus.id === e.id)
        if (!entry || !e.doors || Math.abs(e.speed) > 0.04 || frame.sim_time - entry.start >= 2) return
        step = entry
    } else return
    const active = steps.get(frame)
    if (active) active.push(step)
    else steps.set(frame, [step])
}
