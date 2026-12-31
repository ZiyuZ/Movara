import type { EntitySnapshot, Viewpoint } from '@/generated'

// Durations are upper bounds in simulation seconds. Door, departure and
// location cues follow the bus even if its dwell time or speed changes.
export type TourShot = {
    title: string
    seconds: number
    until?: 'opens' | 'departs' | { x: number; y: number; radius: number }
    wide?: boolean
} & ({ camera: string } | { follow: 'chase' | 'hood'; drive?: boolean })

export type ExampleTour = {
    plan: string
    headsign: string
    shots: readonly TourShot[]
}

export const dusartplein: ExampleTour = {
    plan: '20a · 大学方向',
    headsign: '20a Maastricht',
    shots: [
        { camera: 'Dusartplein · 站房和外檐', title: 'Under the canopy', seconds: 5 },
        { camera: '候车室 · 无靠背长凳', title: 'Inside the waiting room', seconds: 6 },
        { camera: '公交岛 · 发车', title: 'Departures from the island', seconds: 7 },
        { camera: '广场和站区', title: 'Dusartplein and the R70', seconds: 6, wide: true },
        { camera: '老兵营门楼', title: 'The old barracks', seconds: 5 },
        { camera: '枢纽俯视', title: 'Two directions, one island', seconds: 8 },
        { follow: 'chase', title: '20a · Approaching the stop', seconds: 9 },
        { camera: 'R70 · 进站', title: '20a · Pulling in', seconds: 26, until: 'opens' },
        { camera: '前门上车', title: '20a · Boarding', seconds: 22, until: 'departs' },
        { follow: 'chase', drive: true, title: '20a · Leaving Dusartplein', seconds: 9 },
        { follow: 'hood', drive: true, title: '20a · Past the city campus', seconds: 10 },
        // Hand over on the straight beyond the S-bend. The chase view lets
        // a new driver see the back wheels and both edges of the lane.
        { follow: 'chase', drive: true, title: 'N702 · Towards Diepenbeek', seconds: 20,
            until: { x: 173, y: 215, radius: 5 } },
    ],
}

export function hasTourViews(tour: ExampleTour, cameras: readonly Viewpoint[] | undefined) {
    return tour.shots.every(
        shot => !('camera' in shot) || cameras?.filter(view => view.name === shot.camera).length === 1,
    )
}

// A headsign can be shared by several vehicles on the line. Follow the
// closest inbound service on the initial frame and keep that same vehicle.
type Service = Pick<EntitySnapshot, 'headsign' | 'service_target' | 'pose' | 'id' | 'motion_status'>
export function tourVehicle(tour: ExampleTour, vehicles: readonly Service[]) {
    let nearest = Infinity
    let id: number | undefined
    for (const vehicle of vehicles) {
        if (vehicle.motion_status !== 'Active' || vehicle.headsign !== tour.headsign) continue
        const stop = vehicle.service_target
        if (!stop) continue
        const { x, y } = vehicle.pose.position
        const distance = Math.hypot(stop.x - x, stop.y - y)
        if (distance < nearest) {
            nearest = distance
            id = vehicle.id
        }
    }
    return id
}

export function shotEnded(
    shot: TourShot,
    elapsed: number,
    bus: Pick<EntitySnapshot, 'doors' | 'speed' | 'pose'>,
) {
    if (elapsed >= shot.seconds) return true
    // The boarding camera points at the front right door. Rear-door
    // alighting can begin independently.
    if (shot.until === 'opens') return (bus.doors?.fraction[1] ?? 0) > 0.08
    if (shot.until === 'departs') return !bus.doors && bus.speed > 0.5
    if (shot.until) {
        const { x, y } = bus.pose.position
        return Math.hypot(x - shot.until.x, y - shot.until.y) <= shot.until.radius
    }
    return false
}
