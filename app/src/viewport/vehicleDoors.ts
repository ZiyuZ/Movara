import { type Object3D, Vector3 } from 'three'
import type { DoorState, VehicleDoor } from '@/generated'

export const slots: VehicleDoor[] = ['FrontLeft', 'FrontRight', 'RearLeft', 'RearRight']

// Independent rigid joints, metres and radians in GLB bind space. Several
// leaves may share a slot. A plug door swings clear before it travels.
type Joint = {
    slot: VehicleDoor
    kind: 'swing' | 'slide' | 'plug'
    angle?: number
    offset?: [number, number, number]
}

function smooth(x: number) {
    const t = Math.min(1, Math.max(0, x))
    return t * t * (3 - 2 * t)
}

export function doorRig(body: Object3D) {
    const motions: ((state?: DoorState) => void)[] = []
    body.traverse((node) => {
        const joint = node.userData.movaraDoor as Joint | undefined
        if (!joint) return
        const index = slots.indexOf(joint.slot)
        if (index < 0) return
        const closed = node.position.clone()
        const rotation = node.rotation.y
        const offset = new Vector3(...(joint.offset ?? [0, 0, 0]))
        let previous = 0
        motions.push((state) => {
            const t = state?.fraction[index] ?? 0
            if (t === previous) return
            previous = t
            if (joint.kind === 'swing') {
                node.rotation.y = rotation + smooth(t) * (joint.angle ?? 0)
            } else {
                const gap = joint.kind === 'plug' ? 0.32 : 0.23
                node.position.copy(closed)
                node.position.z += offset.z * smooth(t / gap)
                node.position.x += offset.x * smooth((t - gap * 0.68) / (1 - gap * 0.68))
                node.position.y += offset.y * smooth(t)
            }
        })
    })
    if (motions.length)
        return (state?: DoorState) => {
            for (const motion of motions) motion(state)
        }
}
