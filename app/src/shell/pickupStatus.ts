import type { EntitySnapshot, PassengerPickup } from '@/generated'

export type PickupStatus = {
    id?: number
    state:
        | 'Arriving passenger'
        | 'At the curb'
        | 'Passenger boarding'
        | 'On board'
        | 'Drop-off bay'
        | 'Passenger alighted'
    action?:
        | 'Forward to bay'
        | 'Past bay'
        | 'Align with curb'
        | 'Stop before opening the door'
        | 'Open rear right'
        | 'Open both bus doors'
        | 'Open bus entrance'
        | 'Open bus exit'
        | 'Keep bus doors open'
        | 'Keep door open'
        | 'Close doors to drive'
    metres?: string
    service?: string
    passenger?: EntitySnapshot
}

type Match = { passenger: EntitySnapshot; pickup: PassengerPickup; rank: number }

// Match the physical bay, including its level. Do not suggest a door on
// a parallel loading aisle or for a passenger already collecting another car.
export function pickupStatus(
    car: EntitySnapshot,
    entities: readonly EntitySnapshot[],
): PickupStatus | undefined {
    if (!car.vehicle_model) return
    const bus = car.vehicle_model === 'HigerA10'
    const service = bus ? (car.service_headsign ?? car.headsign) : undefined
    const manual = car.control_mode === 'ExternalControl'
    const alighted = car.alighted
    const departure = manual && alighted == null ? car.dropoff_bay : undefined
    const open = car.doors?.requested
    const close = manual && (open?.[3] || (bus && open?.[1])) ? 'Close doors to drive' : undefined
    if (car.boarded != null && !(bus && departure))
        return {
            id: car.boarded,
            state: 'On board',
            action: close,
            service,
        }
    const here = car.pose.position
    const target = car.service_target ?? here
    if (Math.hypot(target.x - here.x, target.y - here.y) > 32 && alighted == null) return
    let best: Match | undefined
    for (const passenger of entities) {
        const pickup = passenger.pickup
        if (!pickup || (pickup.boarding != null && pickup.boarding !== car.id)) continue
        if (
            car.boarded != null ||
            (bus ? !service || pickup.bus_service !== service : !!pickup.bus_service)
        )
            continue
        const { bay } = pickup
        if (Math.abs(bay.z - here.z) > 0.3) continue
        if (Math.hypot(target.x - bay.x, target.y - bay.y) > (car.service_target ? 1.2 : 2.5))
            continue
        const rank = pickup.boarding === car.id ? 2 : pickup.waiting ? 1 : 0
        if (!best || rank > best.rank || (rank === best.rank && passenger.id < best.passenger.id))
            best = { passenger, pickup, rank }
    }
    if (!best && alighted != null)
        return {
            id: alighted,
            state: 'Passenger alighted',
            passenger: entities.find((e) => e.id === alighted),
            action: close,
            ...(service && { service }),
        }
    let result: PickupStatus
    let bay, heading
    if (departure) {
        bay = departure.position
        heading = departure.yaw
        result = { state: 'Drop-off bay' }
    } else if (best) {
        const { passenger, pickup } = best
        bay = pickup.bay
        heading = pickup.heading
        result = {
            passenger,
            id: passenger.id,
            state:
                pickup.boarding != null
                    ? 'Passenger boarding'
                    : pickup.waiting
                      ? 'At the curb'
                      : 'Arriving passenger',
        }
    } else return
    if (service) result.service = service
    const dx = bay.x - here.x
    const dy = bay.y - here.y
    const c = Math.cos(heading),
        s = Math.sin(heading)
    const along = dx * c + dy * s
    const across = dx * s - dy * c
    const direction = Math.cos(car.pose.yaw - heading)
    if (along < -3.5 || Math.abs(across) > 4.5 || direction < 0.6) return
    if (!manual) return result
    // Same tolerances as Visit::door and the manual door interlock.
    if (Math.abs(along) > 1.1) {
        result.action = along > 0 ? 'Forward to bay' : 'Past bay'
        result.metres = Math.abs(along).toFixed(1)
    } else if (Math.abs(across) > 0.45 || direction < Math.cos(0.2))
        result.action = 'Align with curb'
    else if (Math.abs(car.speed) > 0.01) result.action = 'Stop before opening the door'
    else if (bus) {
        const front = best && !open?.[1]
        const middle = departure && !open?.[3]
        result.action =
            front && middle
                ? 'Open both bus doors'
                : front
                  ? 'Open bus entrance'
                  : middle
                    ? 'Open bus exit'
                    : 'Keep bus doors open'
    } else if (!open?.[3]) result.action = 'Open rear right'
    else result.action = 'Keep door open'
    return result
}
