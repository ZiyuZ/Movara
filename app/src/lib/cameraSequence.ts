import type { CameraShot, Vec3 } from '@/generated'

// The presentation belongs to a single viewer. Seeking a shot must never
// issue a command to the shared traffic session or change a recorded frame.
export class CameraSequence {
    readonly starts: number[] = []
    readonly duration: number
    readonly eye: Vec3
    readonly target: Vec3
    index = 0
    time = 0
    sceneTime = 0
    playing = true

    constructor(readonly name: string, readonly shots: readonly CameraShot[]) {
        let total = 0
        for (const shot of shots) {
            this.starts.push(total)
            total += shot.duration_s
        }
        this.duration = total
        this.eye = { ...shots[0].eye }
        this.target = { ...shots[0].target }
        this.seek(0)
    }

    get shot() {
        return this.shots[this.index]
    }

    advance(dt: number) {
        if (this.playing && dt > 0) this.seek(this.time + dt)
    }

    seek(t: number) {
        this.time = Math.min(this.duration, Math.max(0, t))
        if (this.time === this.duration) this.playing = false
        while (this.index && this.time < this.starts[this.index]) this.index--
        while (this.index + 1 < this.shots.length && this.time >= this.starts[this.index + 1]) this.index++
        const shot = this.shot
        const local = this.time - this.starts[this.index]
        this.sceneTime = shot.scene_time_s + local
        const alpha = local / shot.duration_s
        interpolate(this.eye, shot.eye, shot.end_eye ?? shot.eye, alpha)
        interpolate(this.target, shot.target, shot.end_target ?? shot.target, alpha)
    }

    toggle() {
        if (this.time === this.duration) this.seek(0)
        this.playing = !this.playing
    }
}

function interpolate(out: Vec3, a: Vec3, b: Vec3, alpha: number) {
    out.x = a.x + (b.x - a.x) * alpha
    out.y = a.y + (b.y - a.y) * alpha
    out.z = a.z + (b.z - a.z) * alpha
}
