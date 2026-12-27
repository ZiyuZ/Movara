import { noiseBurst } from './transient'
import type { ContactImpact, VehicleBody, WorldSnapshot } from '@/generated'

// Acoustic estimates in kg. The simulation records contact velocities and
// stops the participants, but does not solve for a rigid-body impulse.
const masses: Record<VehicleBody, number> = {
    CityBus: 12000,
    GarbageTruck: 15500,
    Mixer: 22000,
    DeliveryVan: 2600,
    Pickup: 2200,
    Ambulance: 3500,
    Motorcycle: 260,
    ElectricMotorcycle: 180,
    Taxi: 1500,
    Estate: 1650,
}

function body(snapshot: WorldSnapshot, id: number) {
    const e = snapshot.entities.find((actor) => actor.id === id)
    if (e) {
        const mass = e.kind === 'Pedestrian' ? 72 : e.kind === 'Cyclist' ? 95
            : e.vehicle_body ? masses[e.vehicle_body] : 1450
        return { mass, yaw: e.pose.yaw, box: 'Rectangle' in e.footprint ? e.footprint.Rectangle : undefined }
    }
    const hazard = snapshot.hazards.find((h) => h.id === id)
    const mass = hazard?.kind === 'Cone' ? 4 : hazard?.kind === 'Debris' ? 20
        : hazard?.kind === 'FallenCargo' ? 180 : Infinity
    return { mass, yaw: hazard?.pose.yaw ?? 0, box: hazard }
}

type Body = ReturnType<typeof body>
function extent(b: Body, axis: number) {
    if (!b.box) return 0
    const a = b.yaw - axis
    return (b.box.length * Math.abs(Math.cos(a)) + b.box.width * Math.abs(Math.sin(a))) / 2
}

// The most separated face axis approximates the contact normal. A passing
// scrape should have little bass even at a high relative speed.
function closing(hit: ContactImpact, a: Body, b: Body) {
    const dx = hit.second_position.x - hit.first_position.x
    const dy = hit.second_position.y - hit.first_position.y
    let gap = -Infinity
    let speed = hit.relative_speed_mps
    for (const side of [a, b]) {
        if (!side.box) continue
        for (const axis of [side.yaw, side.yaw + Math.PI / 2]) {
            const x = Math.cos(axis), y = Math.sin(axis)
            const d = x * dx + y * dy
            const separation = Math.abs(d) - extent(a, axis) - extent(b, axis)
            if (separation <= gap) continue
            gap = separation
            const v = hit.relative_velocity
            speed = Math.max(0, Math.sign(d) * (v.x * x + v.y * y))
        }
    }
    return speed
}

export function impactSound(
    ctx: AudioContext, bus: AudioNode, noise: AudioBuffer,
    hit: ContactImpact, snapshot: WorldSnapshot,
    gain: number, pan: number, cutoff: number,
) {
    if (hit.relative_speed_mps < 0.1 || gain <= 0) return
    const a = body(snapshot, hit.first), b = body(snapshot, hit.second)
    const normal = closing(hit, a, b)
    const mass = 1 / (1 / a.mass + 1 / b.mass)
    const impulse = mass * normal
    const strength = Math.min(1, Math.log1p(impulse / 450) / 3.4)
    const slip = Math.sqrt(Math.max(0, hit.relative_speed_mps ** 2 - normal ** 2))
    const scrape = Math.min(1, slip / 8) * Math.min(1, mass / 400)
    const metal = Math.min(a.mass, b.mass) > 80
    const now = ctx.currentTime
    const output = new GainNode(ctx, { gain })
    output.connect(new BiquadFilterNode(ctx, { frequency: cutoff, Q: 0 }))
        .connect(new StereoPannerNode(ctx, { pan })).connect(bus)

    // Excite the body, then layer the initial crack, panel deformation and
    // sliding friction. Reuse the street noise buffer at independent offsets.
    function burst(delay: number, hz: number, end: number, level: number, duration: number) {
        const offset = (hit.id * 0.37 + delay * 7) % 1
        noiseBurst(output, noise, now + delay, offset, level, duration, hz, end)
    }
    const tone = 85 + 110 / (1 + mass / 270)
    burst(0, tone * 1.7, tone * 0.53, 8 * strength, 0.27 + strength * 0.42)
    burst(0, metal ? 3500 : 850, 420, 1.7 * strength, 0.09 + strength * 0.11)
    if (!metal) return
    burst(0.021, 940, 210, 2.2 * strength, 0.18 + 0.28 * strength)
    burst(0.054, 2300, 560, 0.88 * scrape, 0.25 + 0.55 * scrape)
    if (strength > 0.4) {
        burst(0.087, 560, 190, 0.94 * strength, 0.25)
        burst(0.154, 1850, 810, 0.31 * strength, 0.36)
    }
}
