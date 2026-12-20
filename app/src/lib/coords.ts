import { Euler, Vector3 } from 'three'
import type { Pose3, Vec3 } from '@/generated'

export function toThree({ x, y, z }: Vec3, out = new Vector3()) {
    return out.set(x, z, -y)
}
export function toMovara({ x, y, z }: Vector3): Vec3 {
    return { x, y: -z, z: y }
}

// Intrinsic yaw-pitch-roll around Z,Y,X becomes Y,-Z,X. Forward stays +X.
export function toEuler(pose: Pick<Pose3, 'yaw' | 'pitch' | 'roll'>, out = new Euler()) {
    return out.set(pose.roll, pose.yaw, -pose.pitch, 'YZX')
}
export function fromEuler(euler: Euler) {
    const { x, y, z } = euler.order === 'YZX' ? euler : euler.clone().reorder('YZX')
    return { yaw: y, pitch: -z, roll: x }
}
