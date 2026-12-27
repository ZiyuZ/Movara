import { MathUtils } from 'three'
import type { BladeMotion } from '@/viewport/windshield'
import { Loop } from './loop'
import { noiseBurst } from './transient'

// Bake individual drops into a stereo loop once. Each strike has a short splash
// and a damped resonance from the glass or roof. Wrap tails across the seam.
function patter(ctx: AudioContext, seconds: number, density: number) {
    const rate = 24000
    const buffer = ctx.createBuffer(2, rate * seconds, rate)
    const left = buffer.getChannelData(0)
    const right = buffer.getChannelData(1)
    for (let n = 0; n < seconds * density; n++) {
        const start = Math.floor(Math.random() * left.length)
        const pan = Math.random()
        const roof = Math.random() < 0.6
        const hz = roof ? 260 + 430 * Math.random() : 900 + 1800 * Math.random()
        const decay = Math.exp(-1 / (rate * (roof ? 0.008 : 0.003)))
        const k = 2 * Math.cos((2 * Math.PI * hz) / rate)
        let a = 0,
            b = Math.sin((2 * Math.PI * hz) / rate)
        let level = 0.025 + Math.random() ** 3 * 0.29
        for (let i = 0; level > 0.0005; i++) {
            const j = (start + i) % left.length
            const sample = level * (a * 0.64 + Math.random() - 0.5)
            left[j] += sample * (1 - 0.76 * pan)
            right[j] += sample * (0.24 + 0.76 * pan)
            const next = k * b - a
            a = b
            b = next
            level *= decay
        }
    }
    return buffer
}

// Independent lengths prevent a repeating accent in sustained rain. Increase
// the number of audible strikes without pitching the roof resonance up an octave.
const layers = [
    { seconds: 7, density: 8, start: 0, full: 0.18 },
    { seconds: 5.3, density: 43, start: 0.09, full: 0.55 },
    { seconds: 3.9, density: 156, start: 0.36, full: 1 },
]

export class RainSound {
    active = false
    private wash: Loop
    private drops: Loop[]
    private wipe: Loop
    private air: BiquadFilterNode
    private rubber: BiquadFilterNode
    private pan: StereoPannerNode
    private strikes: AudioBuffer[] = []
    private previous = 0

    constructor(
        private ctx: AudioContext,
        master: AudioNode,
        private noise: AudioBuffer,
    ) {
        this.air = new BiquadFilterNode(ctx, { Q: -4 })
        const street = new BiquadFilterNode(ctx, { type: 'highpass', frequency: 280 })
        street.connect(this.air).connect(master)
        this.wash = new Loop(ctx, street, 0.24)
        this.drops = layers.map(() => new Loop(ctx, master, 0))
        this.pan = new StereoPannerNode(ctx)
        this.rubber = new BiquadFilterNode(ctx, { type: 'bandpass' })
        this.rubber.connect(this.pan).connect(master)
        this.wipe = new Loop(ctx, this.rubber, 0.71)
    }

    reset(now: number) {
        this.active = false
        this.previous = 0
        for (const loop of [this.wash, ...this.drops, this.wipe]) loop.set(undefined, now, 1, 0)
    }

    update(
        now: number,
        rain: number,
        cabin: number,
        speed: number,
        blade: BladeMotion | undefined,
        bus: AudioNode,
    ) {
        const travel = Math.min(1, speed / 22) * cabin
        const falling = rain > 0.001
        this.air.frequency.setTargetAtTime(5100 - 3800 * cabin + 950 * rain, now, 0.14)
        this.wash.set(
            falling ? this.noise : undefined,
            now,
            1.13,
            rain ** 0.85 * (0.17 - 0.065 * cabin),
        )
        for (let i = 0; i < layers.length; i++) {
            const { seconds, density, start, full } = layers[i]
            const weight = Math.sqrt(MathUtils.smoothstep(rain, start, full))
            const audible = falling && weight > 0
            if (audible) this.strikes[i] ??= patter(this.ctx, seconds, density)
            this.drops[i].set(
                audible ? this.strikes[i] : undefined,
                now,
                0.86 + 0.12 * rain + 0.18 * travel,
                weight * (0.22 + 0.5 * cabin + 0.2 * travel),
            )
        }

        // The rendered blades already account for spray, intermittent pauses,
        // manual speed changes and the final return stroke when switched off.
        const phase = blade?.phase ?? 0
        if (blade && (phase > 0 || this.previous > 0)) {
            const wet = Math.min(1, blade.water * 1.7)
            const sweepSpeed = Math.abs(Math.sin(phase * 2 * Math.PI)) * blade.rate
            const returning = phase >= 0.5
            this.pan.pan.setTargetAtTime(-0.26 * Math.cos(phase * 2 * Math.PI), now, 0.04)
            this.rubber.frequency.setTargetAtTime(380 + 360 * sweepSpeed + 230 * wet, now, 0.04)
            this.rubber.Q.setTargetAtTime(2.6 - 1.8 * wet, now, 0.05)
            this.wipe.set(
                phase || falling ? this.noise : undefined,
                now,
                0.8 + sweepSpeed * 0.3,
                cabin * sweepSpeed * (returning ? 0.29 : 0.24),
            )
            if (
                (this.previous > 0 && phase < this.previous) ||
                (this.previous < 0.5 && returning)
            ) {
                const hz = returning ? 560 : 390
                noiseBurst(
                    bus,
                    this.noise,
                    now,
                    Math.random(),
                    cabin * 0.52,
                    0.105,
                    hz,
                    145,
                    'lowpass',
                    3,
                )
            }
        } else this.wipe.set(undefined, now, 1, 0)
        this.previous = phase
        this.active = falling || phase > 0
    }
}
