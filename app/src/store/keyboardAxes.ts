// A small initial pressure makes a tap register on the first tick. Each axis
// measures its own hold time in milliseconds, independent of key repeat or FPS.
function pressure(ms: number, duration: number, initial: number) {
    return initial + (1 - initial) * Math.min(1, ms / duration)
}

export class KeyboardAxes {
    throttle = 0
    brake = 0
    steer = 0
    private gasSince?: number
    private brakeSince?: number
    private turnSince = 0
    private direction = 0
    private steeringLimit = 1

    motion(speed: number, length: number) {
        // Keep full lock at low speed and limit lateral acceleration at speed.
        this.steeringLimit = Math.min(1, Math.atan2(5.5 * length * 0.62, speed ** 2) / 0.6)
    }

    clear() {
        this.gasSince = this.brakeSince = undefined
        this.direction = this.steer = this.throttle = this.brake = 0
    }

    sample(keys: Set<string>, now: number) {
        const left = keys.has('KeyA') || keys.has('ArrowLeft')
        const right = keys.has('KeyD') || keys.has('ArrowRight')
        const direction = Number(left) - Number(right)
        if (direction !== this.direction) {
            this.direction = direction
            this.turnSince = now
        }
        this.steer = direction * pressure(now - this.turnSince, 600, 0.035) * this.steeringLimit

        const braking = keys.has('KeyS') || keys.has('ArrowDown')
        if (braking) this.brakeSince ??= now
        else this.brakeSince = undefined
        this.brake = keys.has('Space')
            ? 1
            : this.brakeSince === undefined
              ? 0
              : pressure(now - this.brakeSince, 1050, 0.075)

        // Braking cancels throttle buildup even if W remains held.
        if (!this.brake && (keys.has('KeyW') || keys.has('ArrowUp'))) this.gasSince ??= now
        else this.gasSince = undefined
        this.throttle = this.gasSince === undefined ? 0 : pressure(now - this.gasSince, 700, 0.04)
    }
}
