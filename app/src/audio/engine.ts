import type { EntitySnapshot } from '@/generated'
import { vehiclePath } from '@/store/actorAssets'

const loops = ['petrol', 'compact', 'drive', 'cabin', 'diesel', 'truck'] as const
type Recording = (typeof loops)[number]
type Bank = Map<Recording, AudioBuffer>

// Decode once per audio context, only after the user has enabled sound.
export async function loadEngines(ctx: AudioContext) {
    const bank: Bank = new Map()
    await Promise.all(
        loops.map(async (name) => {
            try {
                const response = await fetch(
                    import.meta.env.BASE_URL + 'assets/cc0/engines/' + name + '.wav',
                )
                if (response.ok)
                    bank.set(name, await ctx.decodeAudioData(await response.arrayBuffer()))
            } catch {
                // A missing sample should not disable road noise or the rest of the street.
            }
        }),
    )
    return bank
}

type Profile = {
    idle: Recording
    running: Recording
    rpm: number
    shift: number
    tone: number
    level: number
}
const sedan: Profile = {
    idle: 'petrol',
    running: 'drive',
    rpm: 790,
    shift: 2150,
    tone: 0.96,
    level: 0.89,
}
const compact: Profile = {
    idle: 'compact',
    running: 'drive',
    rpm: 880,
    shift: 2450,
    tone: 1.07,
    level: 0.81,
}
const utility: Profile = {
    idle: 'petrol',
    running: 'compact',
    rpm: 740,
    shift: 2050,
    tone: 0.88,
    level: 0.98,
}
const van: Profile = {
    idle: 'diesel',
    running: 'drive',
    rpm: 830,
    shift: 1920,
    tone: 1.05,
    level: 1.05,
}
const bus: Profile = {
    idle: 'diesel',
    running: 'truck',
    rpm: 620,
    shift: 1450,
    tone: 0.79,
    level: 1.21,
}
const truck: Profile = {
    idle: 'truck',
    running: 'diesel',
    rpm: 670,
    shift: 1580,
    tone: 0.93,
    level: 1.27,
}

function profile(e: EntitySnapshot) {
    switch (e.vehicle_body) {
        case 'CityBus':
            return bus
        case 'GarbageTruck':
        case 'Mixer':
            return truck
        case 'DeliveryVan':
        case 'Ambulance':
            return van
        case 'Pickup':
            return utility
        case 'Estate':
        case 'Taxi':
            return sedan
    }
    const file = vehiclePath(e) ?? ''
    if (/hatchback|audia2|micra|citroenc3/.test(file)) return compact
    if (/suv|patrol|grantourer|etron/.test(file)) return utility
    return sedan
}

class Layer {
    private source?: AudioBufferSourceNode
    private volume?: GainNode
    constructor(
        private ctx: AudioContext,
        private output: AudioNode,
        private offset: number,
    ) {}

    set(buffer: AudioBuffer | undefined, now: number, rate: number, level: number) {
        if (this.source?.buffer !== buffer) {
            if (this.source) {
                this.volume!.gain.setTargetAtTime(0, now, 0.02)
                this.source.stop(now + 0.12)
                this.source = undefined
            }
            if (!buffer) return
            this.source = new AudioBufferSourceNode(this.ctx, {
                buffer,
                loop: true,
                playbackRate: rate,
            })
            this.volume = new GainNode(this.ctx, { gain: 0 })
            this.source.connect(this.volume).connect(this.output)
            this.source.start(now, this.offset * buffer.duration)
        }
        this.source?.playbackRate.setTargetAtTime(rate, now, 0.095)
        this.volume?.gain.setTargetAtTime(level, now, 0.065)
    }
}

const ratios = [3.65, 2.12, 1.45, 1.06, 0.82, 0.65]

// The samples retain combustion irregularities. Crossfade between RPM bands
// rather than pitching an idle loop through the entire rev range.
export class Engine {
    id?: number
    private gear = 0
    private idle: Layer
    private running: Layer
    private interior: Layer
    private tires: GainNode
    private road: BiquadFilterNode
    private level: GainNode
    private stereo: StereoPannerNode
    private air: BiquadFilterNode

    constructor(ctx: AudioContext, bus: AudioNode, noise: AudioBuffer, offset: number) {
        this.stereo = new StereoPannerNode(ctx)
        this.level = new GainNode(ctx, { gain: 0 })
        this.air = new BiquadFilterNode(ctx, { Q: -3 })
        this.air.connect(this.level).connect(this.stereo).connect(bus)
        this.idle = new Layer(ctx, this.air, offset)
        this.running = new Layer(ctx, this.air, (offset + 0.37) % 1)
        this.interior = new Layer(ctx, this.air, offset)
        const rolling = new AudioBufferSourceNode(ctx, { buffer: noise, loop: true })
        this.road = new BiquadFilterNode(ctx, { type: 'bandpass', Q: 0.68 })
        this.tires = new GainNode(ctx, { gain: 0 })
        rolling.connect(this.road).connect(this.tires).connect(this.air)
        rolling.start(0, offset * noise.duration)
    }

    fade(now: number) {
        if (this.id === undefined) return
        this.id = undefined
        this.level.gain.setTargetAtTime(0, now, 0.055)
    }

    update(
        entity: EntitySnapshot,
        now: number,
        throttle: number,
        gain: number,
        pan: number,
        cutoff: number,
        doppler: number,
        wet: number,
        bank: Bank,
        cabin: number,
    ) {
        const p = profile(entity)
        const speed = Math.abs(entity.speed)
        const { x, y } = entity.acceleration
        const yaw = entity.pose.yaw
        const acceleration =
            (x * Math.cos(yaw) + y * Math.sin(yaw)) * (entity.reverse_light ? -1 : 1)
        const load = Math.min(1, Math.max(throttle, acceleration / 3, speed * 0.012))
        const shaft = speed * (p.shift / 20 + (entity.id % 7))
        if (this.id !== entity.id || entity.reverse_light) this.gear = 0
        this.id = entity.id
        const upshift = p.shift * (1 + 0.66 * load)
        while (this.gear < ratios.length - 1 && shaft * ratios[this.gear] > upshift) this.gear++
        while (this.gear && shaft * ratios[this.gear] < p.shift * 0.48) this.gear--
        const rpm = Math.min(
            p.shift * 2,
            Math.max(
                p.rpm * (1 + 0.8 * load),
                shaft * (entity.reverse_light ? 3.4 : ratios[this.gear]),
            ),
        )
        const rev = rpm / p.shift
        const blend = Math.min(1, Math.max(0, (rev - 0.41) / 0.46))
        const pitch = doppler * p.tone * (0.982 + (entity.id % 5) * 0.009)
        const level = (0.38 + 0.39 * load + 0.12 * rev) * p.level * (1 - 0.43 * cabin)
        this.idle.set(
            bank.get(p.idle),
            now,
            pitch * Math.min(1.58, (rpm / p.rpm) ** 0.64),
            level * Math.sqrt(1 - blend),
        )
        this.running.set(
            bank.get(p.running),
            now,
            pitch * Math.max(0.65, rev ** 0.67),
            level * Math.sqrt(blend),
        )
        this.interior.set(
            cabin > 0 ? bank.get('cabin') : undefined,
            now,
            pitch * (0.63 + 0.55 * rev),
            cabin * (0.22 + 0.14 * load),
        )
        this.road.frequency.setTargetAtTime((520 + 25 * speed + 810 * wet) * doppler, now, 0.12)
        this.tires.gain.setTargetAtTime(Math.min(1, speed / 21) * (0.31 + wet * 0.32), now, 0.09)
        this.air.frequency.setTargetAtTime(cutoff, now, 0.08)
        this.stereo.pan.setTargetAtTime(pan, now, 0.05)
        this.level.gain.setTargetAtTime(gain, now, 0.05)
    }
}
