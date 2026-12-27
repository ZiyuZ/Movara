import { motorcycle } from '@/store/actorAssets'
import { MathUtils, Vector3, type Camera } from 'three'
import type { EntitySnapshot } from '@/generated'
import { toThree } from '@/lib/coords'
import { recorder } from '@/store/recorder'
import { indicatorLit, type Sample } from '@/viewport/pose'
import type { BladeMotion } from '@/viewport/windshield'
import { Engine, loadEngines } from './engine'
import { impactSound } from './impact'
import { Conversation, footstep } from './pedestrians'
import { noiseBurst } from './transient'
import { RainSound } from './rain'

const radius = 85
const voices = 6
const right = new Vector3()
const eye = new Vector3()
const offset = new Vector3()
const velocity = new Vector3()
const listenerVelocity = new Vector3()
const falloff = (d: number, reach: number) => Math.max(0, 1 - d / reach) / (1 + d / 6)
const stereo = (distance: number) => (0.92 * offset.dot(right)) / Math.hypot(2, distance)
const byDistance = (a: Source, b: Source) => a.distance - b.distance
type Source = { e: EntitySnapshot; distance: number; pan: number; index: number }

function waiting(e: EntitySnapshot) {
    const b = e.pedestrian_behavior
    return e.speed <= 0.32 && b && ('WaitingAtCrosswalk' in b || 'SidewalkWalk' in b)
}

export class StreetMix {
    private engines: Engine[]
    private bank: Awaited<ReturnType<typeof loadEngines>> = new Map()
    private crowd: Conversation
    private weather?: RainSound
    private noise: AudioBuffer
    private master: GainNode
    private lastStep = new Map<number, number>()
    private effects?: GainNode
    private indicator?: number
    private lit = false
    private replay = false
    private run?: string
    private time = -1

    constructor(private ctx: AudioContext) {
        const limiter = new DynamicsCompressorNode(ctx, {
            threshold: -14,
            knee: 8,
            ratio: 6,
            attack: 0.004,
            release: 0.18,
        })
        this.master = new GainNode(ctx, { gain: 0 })
        this.master.connect(limiter).connect(ctx.destination)
        void loadEngines(ctx).then((bank) => {
            this.bank = bank
        })
        this.noise = ctx.createBuffer(1, ctx.sampleRate * 2, ctx.sampleRate)
        const samples = this.noise.getChannelData(0)
        for (let i = 0; i < samples.length; i++) samples[i] = Math.random() * 2 - 1
        this.engines = Array.from(
            // One spare lets a passing car fade out as its replacement fades in.
            { length: voices + 1 },
            (_, i) => new Engine(ctx, this.master, this.noise, i / (voices + 1)),
        )
        this.crowd = new Conversation(ctx, this.master, this.noise)
    }

    private transientBus() {
        if (!this.effects) {
            this.effects = new GainNode(this.ctx)
            this.effects.connect(this.master)
        }
        return this.effects
    }

    private clearTransients() {
        this.effects?.disconnect()
        this.effects = undefined
        this.indicator = undefined
        this.lastStep.clear()
    }

    private relay(car: EntitySnapshot | undefined, time: number, level: number) {
        if (!car || !car.kind.endsWith('Vehicle') || !(car.left_blinker || car.right_blinker)) {
            this.indicator = undefined
            return
        }
        // Both lamps share one relay. Use the displayed simulation clock so a
        // pause, a frame drop or a replay speed change never queues extra ticks.
        const lit = indicatorLit(time)
        const edge = this.indicator === car.id ? lit !== this.lit : lit
        this.indicator = car.id
        this.lit = lit
        if (!edge || !level) return
        const bus = this.transientBus()
        const now = this.ctx.currentTime
        const hz = lit ? 1760 : 1220
        const gain = level * (lit ? 0.53 : 0.43)
        noiseBurst(bus, this.noise, now, 0.32, gain, 0.034, hz, hz * 0.83, 'bandpass', 3, 0.0008)
        noiseBurst(bus, this.noise, now + 0.006, 0.7, gain * 0.73, 0.06, hz * 0.46, hz * 0.34)
    }

    silence() {
        const now = this.ctx.currentTime
        this.master.gain.cancelScheduledValues(now).setTargetAtTime(0, now, 0.02)
        this.weather?.reset(now)
        this.clearTransients()
        this.time = -1
    }

    update(
        sample: Sample,
        camera: Camera,
        center: Vector3,
        followed: EntitySnapshot | undefined,
        hood: boolean,
        throttle: number,
        volume: number,
        rain: number,
        blade?: BladeMotion,
    ) {
        const { to, time } = sample
        const now = this.ctx.currentTime
        const replay = !!recorder.selected()
        const previous = this.time
        const continuous =
            previous >= 0 &&
            this.run === to.run_id &&
            this.replay === replay &&
            time >= previous &&
            time - previous <= Math.max(0.6, to.dt)
        // Long frames invalidate point events, but should not restart the rain bed.
        if (this.run !== to.run_id || time < previous || this.replay !== replay)
            this.weather?.reset(now)
        if (!continuous) {
            this.clearTransients()
            this.replay = replay
            for (const voice of this.engines) voice.fade(now)
            this.run = to.run_id
        }
        this.time = time
        // Fade if the tab or rendering loop stalls without a final frame.
        this.master.gain
            .cancelScheduledValues(now)
            .setTargetAtTime(volume / 100, now, 0.035)
            .setTargetAtTime(0, now + 1.2, 0.12)
        eye.copy(camera.position).add(center)
        right.set(1, 0, 0).applyQuaternion(camera.quaternion)
        // Blend into the followed vehicle as the camera descends. Camera
        // zoom speed itself must not produce a Doppler sweep.
        const riding = followed
            ? 1 -
              MathUtils.smoothstep(toThree(followed.pose.position, offset).distanceTo(eye), 10, 26)
            : 0
        if (followed) toThree(followed.linear_velocity, listenerVelocity).multiplyScalar(riding)
        else listenerVelocity.set(0, 0, 0)
        const cabin = hood && followed?.kind.endsWith('Vehicle') && !motorcycle(followed.vehicle_body) ? riding : 0
        if (rain > 0.001 || blade?.phase || this.weather?.active) {
            this.weather ??= new RainSound(this.ctx, this.master, this.noise)
            this.weather.update(
                now,
                rain,
                cabin,
                Math.abs(followed?.speed ?? 0),
                blade,
                this.transientBus(),
            )
        }
        this.relay(followed, time, riding * (hood ? 1 : 0.42))
        if (continuous) {
            recorder.impactsBetween(previous, time, (hit, frame) => {
                toThree(hit.first_position, offset).lerp(
                    toThree(hit.second_position, velocity),
                    0.5,
                )
                offset.sub(eye)
                offset.y += 0.65
                const d = offset.length()
                if (d > radius) return
                const own = followed && (hit.first === followed.id || hit.second === followed.id)
                const gain = falloff(d, radius) * (1 - (own ? 0.18 : 0.6) * cabin)
                const pan = stereo(d)
                const cutoff = (10500 - 8200 * cabin) / (1 + d * 0.045)
                impactSound(
                    this.ctx,
                    this.transientBus(),
                    this.noise,
                    hit,
                    frame.snapshot,
                    gain,
                    pan,
                    cutoff,
                )
            })
        }
        const cars: (Source & { rank: number })[] = []
        const people: Source[] = []
        const { entities, environment } = to.snapshot
        for (let index = 0; index < entities.length; index++) {
            const e = entities[index]
            if (e.kind === 'Cyclist' || e.motion_status !== 'Active') continue
            toThree(e.pose.position, offset).sub(eye)
            offset.y += e.kind === 'Pedestrian' ? 1.5 : 0.65
            if (offset.lengthSq() >= radius * radius) continue
            const distance = offset.length()
            const pan = stereo(distance)
            if (e.kind === 'Pedestrian') {
                if (distance < 19) people.push({ e, distance, pan, index })
            } else {
                const spatial = e === followed ? 1 - riding : 1
                // A small bias keeps nearly equidistant cars from swapping voices.
                const retained = this.engines.some((v) => v.id === e.id)
                const rank = distance * spatial * (retained ? 0.86 : 1)
                cars.push({ e, distance: distance * spatial, pan: pan * spatial, index, rank })
            }
        }
        // Keep each engine attached to its car as neighbours overtake each other.
        cars.sort((a, b) => a.rank - b.rank)
        if (cars.length > voices) cars.length = voices
        const free = this.engines.filter((v) => v.id === undefined)
        for (const voice of this.engines) {
            if (voice.id === undefined) continue
            if (!cars.some(({ e }) => e.id === voice.id)) {
                voice.fade(now)
                free.push(voice)
            }
        }
        for (const { e, distance, pan } of cars) {
            const voice = this.engines.find((v) => v.id === e.id) ?? free.shift()!
            const own = riding && e === followed
            toThree(e.pose.position, offset).sub(eye).normalize()
            toThree(e.linear_velocity, velocity).sub(listenerVelocity)
            const radial = Math.max(-48, Math.min(48, velocity.dot(offset)))
            const level =
                ((1 - MathUtils.smoothstep(distance, 36, radius)) / Math.hypot(1, distance / 3.6)) *
                (own ? 0.8 + riding * 0.15 - 0.51 * cabin : 0.8 - 0.53 * cabin)
            const cutoff = (8200 - 7100 * cabin) / (1 + distance * 0.058)
            voice.update(
                e,
                now,
                e.kind === 'EgoVehicle' ? throttle : 0,
                level,
                pan * (1 - 0.36 * cabin),
                cutoff,
                343 / (343 + radial),
                environment.road_wetness,
                this.bank,
                own ? cabin : 0,
            )
        }

        people.sort(byDistance)
        const outside = 1 - 0.82 * cabin
        const steps = new Map<number, number>()
        let group = 0
        for (const { e, distance, pan, index } of people.slice(0, 12)) {
            if (e.speed > 0.32) {
                if (distance > 10 || steps.size >= 4) continue
                const step = Math.floor((recorder.phase(to, index) ?? 0) / (e.height * 0.395))
                const last = this.lastStep.get(e.id)
                if (last !== undefined && step > last)
                    footstep(
                        this.ctx,
                        this.master,
                        this.noise,
                        outside * falloff(distance, 11) * 0.36,
                        pan,
                    )
                steps.set(e.id, step)
            } else if (!group && waiting(e)) {
                // Proximity is a sound cue, not a change to pedestrian behaviour.
                let count = 1
                const p = e.pose.position
                for (const other of people) {
                    if (other.e === e || !waiting(other.e)) continue
                    const q = other.e.pose.position
                    if (Math.hypot(p.x - q.x, p.y - q.y, p.z - q.z) < 2.6) count++
                    if (count === 3) break
                }
                if (count > 1) {
                    group = count
                    this.crowd.update(now, outside * falloff(distance, 19) * 0.42, pan, group)
                }
            }
        }
        if (!group) this.crowd.update(now, 0, 0, 0)
        this.lastStep = steps
    }
}
