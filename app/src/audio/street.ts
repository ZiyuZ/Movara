import { MathUtils, Vector3, type Camera } from 'three'
import type { EntitySnapshot } from '@/generated'
import { toThree } from '@/lib/coords'
import { recorder } from '@/store/recorder'
import type { Sample } from '@/viewport/pose'
import { Engine, loadEngines } from './engine'
import { Conversation, footstep } from './pedestrians'

const radius = 85
const voices = 6
const right = new Vector3()
const eye = new Vector3()
const offset = new Vector3()
const velocity = new Vector3()
const listenerVelocity = new Vector3()
const falloff = (d: number, reach: number) => Math.max(0, 1 - d / reach) / (1 + d / 6)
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
    private noise: AudioBuffer
    private master: GainNode
    private lastStep = new Map<number, number>()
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
            { length: voices },
            (_, i) => new Engine(ctx, this.master, this.noise, i / voices),
        )
        this.crowd = new Conversation(ctx, this.master, this.noise)
    }

    silence() {
        const now = this.ctx.currentTime
        this.master.gain.cancelScheduledValues(now).setTargetAtTime(0, now, 0.02)
        this.lastStep.clear()
    }

    update(
        sample: Sample,
        camera: Camera,
        center: Vector3,
        followed: EntitySnapshot | undefined,
        hood: boolean,
        throttle: number,
        volume: number,
    ) {
        const { to, from, alpha } = sample
        const now = this.ctx.currentTime
        const time = from.sim_time + alpha * (to.sim_time - from.sim_time)
        if (this.run !== to.run_id || time < this.time || time - this.time > 0.6) {
            this.lastStep.clear()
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
        const cabin = hood && followed?.kind.endsWith('Vehicle') ? riding : 0
        const cars: Source[] = []
        const people: Source[] = []
        const { entities, environment } = to.snapshot
        for (let index = 0; index < entities.length; index++) {
            const e = entities[index]
            if (e.kind === 'Cyclist' || e.motion_status !== 'Active') continue
            toThree(e.pose.position, offset).sub(eye)
            offset.y += e.kind === 'Pedestrian' ? 1.5 : 0.65
            if (offset.lengthSq() >= radius * radius) continue
            const distance = offset.length()
            const pan = (0.92 * offset.dot(right)) / Math.max(1, distance)
            if (e.kind === 'Pedestrian') {
                if (distance < 19) people.push({ e, distance, pan, index })
            } else {
                const spatial = e === followed ? 1 - riding : 1
                cars.push({ e, distance: distance * spatial, pan: pan * spatial, index })
            }
        }
        // Keep each engine attached to its car as neighbours overtake each other.
        cars.sort(byDistance)
        if (cars.length > voices) cars.length = voices
        for (const voice of this.engines) {
            if (!cars.some(({ e }) => e.id === voice.id)) voice.fade(now)
        }
        for (const { e, distance, pan } of cars) {
            const voice =
                this.engines.find((v) => v.id === e.id) ??
                this.engines.find((v) => v.id === undefined)!
            const own = riding && e === followed
            toThree(e.pose.position, offset).sub(eye).normalize()
            toThree(e.linear_velocity, velocity).sub(listenerVelocity)
            const radial = Math.max(-48, Math.min(48, velocity.dot(offset)))
            const level =
                falloff(distance, radius) *
                (own ? 0.8 + riding * 0.15 - 0.51 * cabin : 0.8 - 0.53 * cabin)
            const cutoff = (8200 - 7100 * cabin) / (1 + distance * 0.058)
            voice.update(
                e,
                now,
                e.kind === 'EgoVehicle' ? throttle : 0,
                level,
                pan,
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
