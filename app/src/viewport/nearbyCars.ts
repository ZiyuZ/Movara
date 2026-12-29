import type { Vec3 } from '@/generated'
import { Vector3 } from 'three'
import { toThree } from '@/lib/coords'
import type { DetailScope, LightingQuality } from '@/store/preferences'

// Metres from the driving eye. The larger radius requests a shared model
// without building a rig or increasing the number of rendered vehicles.
const levels = {
    performance: { limit: 2, reach: 42, preload: 0 },
    balanced: { limit: 5, reach: 75, preload: 155 },
    high: { limit: 8, reach: 112, preload: 210 },
    ultra: { limit: 12, reach: 140, preload: 245 },
}

// Keep the selected vehicle outside this budget. Stable membership matters
// more than exact distance ordering when two cars pass side by side.
type Eye = {
    position: Vec3
    forward: Vec3
    velocity?: Vec3
    time: number
}

export class NearbyCars {
    private eye = new Vector3()
    private direction = new Vector3()
    private velocity = new Vector3()
    private offset = new Vector3()
    private relative = new Vector3()
    private time?: number
    private selected = new Set<number>()
    private ids: number[] = []
    private scores: number[] = []
    private run?: string
    private limit = 0
    private reach = 0
    private preload = 0

    begin(
        run: string, scope: DetailScope | 'off', driving: boolean, quality: LightingQuality,
        eye?: Eye,
    ) {
        const dt = eye && this.time !== undefined ? eye.time - this.time : 0
        this.velocity.set(0, 0, 0)
        if (eye) {
            // Use the followed vehicle's velocity, independent of orbit or
            // head movement. A free camera may move between samples, but a
            // flight, seek or project switch is not a closing velocity.
            if (eye.velocity) toThree(eye.velocity, this.velocity)
            else if (this.run === run && dt > 0 && dt <= 0.25) {
                this.velocity.subVectors(eye.position, this.eye).divideScalar(dt)
                if (this.velocity.lengthSq() > 65 ** 2) this.velocity.set(0, 0, 0)
            }
            this.eye.copy(eye.position)
            this.direction.copy(eye.forward)
        }
        this.time = eye?.time
        this.ids.length = this.scores.length = 0
        const active = scope === 'nearby' || (scope === 'drive' && driving)
        if (this.run !== run || !active) this.selected.clear()
        this.run = run
        const level = levels[quality]
        this.limit = active ? level.limit : 0
        this.reach = level.reach
        this.preload = active ? level.preload : 0
    }
    // Closest approach within the look-ahead interval. Cap the gain at
    // each stage so a distant fast vehicle cannot evict a nearby one.
    private predict(d2: number, position: Vec3, velocity: Vec3, seconds: number, gain: number) {
        this.offset.subVectors(position, this.eye)
        toThree(velocity, this.relative).sub(this.velocity)
        const closing = -this.offset.dot(this.relative)
        if (closing <= 0) return d2
        const t = Math.min(seconds, closing / this.relative.lengthSq())
        const future = this.offset.addScaledVector(this.relative, t).lengthSq()
        return Math.max(future, Math.max(0, Math.sqrt(d2) - gain) ** 2)
    }
    canPreload(d2: number) {
        return this.preload > 0 && d2 <= this.preload ** 2
    }
    preloadScore(d2: number, position: Vec3, velocity: Vec3) {
        if (!this.preload || d2 > (this.preload + 80) ** 2) return Infinity
        const projected = this.predict(d2, position, velocity, 2.5, 80)
        if (!this.canPreload(projected)) return Infinity
        const ahead = this.offset.subVectors(position, this.eye).dot(this.direction)
        if (ahead < 0 && d2 > 85 ** 2) return Infinity
        // Keep real distance in the ordering, even on a collision course.
        return (0.3 * d2 + 0.7 * projected) * (ahead < 0 ? 3 : 1)
    }
    has(id: number) {
        return this.selected.has(id)
    }
    accepts(d2: number) {
        return this.limit > 0 && d2 <= Math.min(155, this.reach + 40) ** 2
    }
    consider(id: number, d2: number, position?: Vec3, velocity?: Vec3) {
        if (!this.accepts(d2)) return
        const held = this.has(id)
        const distance = position && velocity && this.preload
            ? this.predict(d2, position, velocity, 0.9, 30) : d2
        if (distance > (this.reach + (held ? 10 : 0)) ** 2) return
        const ahead = position && d2 > 0
            ? this.offset.subVectors(position, this.eye).dot(this.direction) / Math.sqrt(d2) : 1
        const score = (0.65 * d2 + 0.35 * distance) * (held ? 0.64 : 1) *
            (1 + 0.25 * (1 - Math.max(0, ahead)))
        let at = this.scores.length
        while (at && this.scores[at - 1] > score) at--
        if (at >= this.limit) return
        this.ids.splice(at, 0, id)
        this.scores.splice(at, 0, score)
        if (this.ids.length > this.limit) {
            this.ids.pop()
            this.scores.pop()
        }
    }
    finish() {
        const stable =
            this.selected.size === this.ids.length && this.ids.every((id) => this.has(id))
        if (!stable) {
            this.selected.clear()
            for (const id of this.ids) this.selected.add(id)
        }
        return stable
    }
}
