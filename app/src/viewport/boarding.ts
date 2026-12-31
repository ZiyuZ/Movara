import type { Boarding } from '@/store/boarding'

// Higer A10 low entrance, matching the yellow sill and floor in vehicles/bus.py.
// Cross the sill normal to the bus, then turn towards the aisle on a tangent arc.
export function boardingPose(step: Boarding, time: number) {
    const { bus, passenger } = step
    const t = Math.max(0, time - step.start)
    const pace = 1.25
    const ramp = 0.14
    const speed = pace * Math.min(1, t / ramp)
    const distance = t < ramp ? 0.5 * speed * t : pace * (t - ramp / 2)
    const turn = 1.06, radius = 0.61
    const angle = Math.min(Math.PI / 2, Math.max(0, distance - turn) / radius)
    const inward = Math.min(distance, turn) + radius * Math.sin(angle)
    const back = radius * (1 - Math.cos(angle)) + Math.max(0, distance - turn - radius * angle)
    const { yaw, position } = bus.pose
    const c = Math.cos(yaw), s = Math.sin(yaw)
    const foot = passenger.pose.position
    const u = Math.max(0, Math.min(1, (distance - 0.16) / 0.50))
    const rise = u * u * (3 - 2 * u)
    return {
        travel: step.travel + distance,
        actor: {
            ...passenger,
            speed,
            curb_fraction: (passenger.curb_fraction ?? 1) * (1 - rise),
            pose: {
                position: {
                    x: foot.x - s * inward - c * back,
                    y: foot.y + c * inward - s * back,
                    z: foot.z + (position.z + 0.31 - foot.z) * rise,
                },
                yaw: yaw + Math.PI / 2 + angle,
                pitch: passenger.pose.pitch * (1 - rise) + 0.075 * Math.sin(Math.PI * u),
                roll: 0,
            },
        },
    }
}
