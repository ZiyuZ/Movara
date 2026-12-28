import { MathUtils, Vector3, type Group, type Object3D } from 'three'
import type { EntitySnapshot } from '@/generated'
import type { Sample } from './pose'

type Hinge = {
    node: Object3D
    world: Vector3
    yaw: number
    side: number
    length: number
    u: number
    v: number
}

// A pivot in map metres, +X along the closed arm (mirrored for side -1).
// The local +Z faces the approach. Use the physical vehicle envelope so a
// long vehicle straddling the barrier can never have it fall onto its roof.
function clearance(hinge: Hinge, actors: readonly EntitySnapshot[], sample: Sample) {
    const { node, side, length, u, v } = hinge
    let opening = 0
    for (let i = 0; i < actors.length; i++) {
        const actor = actors[i]
        if (actor.motion_status !== 'Active' || !actor.kind.endsWith('Vehicle')) continue
        const p = actor.pose.position
        let x = p.x - node.position.x,
            y = p.y + node.position.z
        if (Math.abs(x) > 36 || Math.abs(y) > 36 || Math.abs(p.z - node.position.y) > 2.7) continue
        if (sample.alpha < 1) {
            const previous = sample.from.snapshot.entities
            const a =
                previous[i]?.id === actor.id ? previous[i] : previous.find((a) => a.id === actor.id)
            if (a) {
                x += (a.pose.position.x - p.x) * (1 - sample.alpha)
                y += (a.pose.position.y - p.y) * (1 - sample.alpha)
            }
        }
        const w = actor.footprint
        if (!('Rectangle' in w)) continue
        const along = v * x - u * y
        const across = side * (u * x + v * y)
        // The detectors slightly overlap at the join for a car changing
        // lanes. A vehicle centred in the adjacent lane opens only its arm.
        const half = w.Rectangle.width / 2
        if (across < -half || across > length + half + 0.26) continue
        const gap = Math.abs(along) - w.Rectangle.length / 2
        const angle = 1 - MathUtils.smoothstep(gap, 2.35, along < 0 ? 9 : 13)
        if (angle >= 1) return 1
        opening = Math.max(opening, angle)
    }
    return opening
}

// Authored glTF meshes keep their geometry and livery in other viewers.
// Derive each rotation from one sample, including pause and reverse seeks.
export function barrierArms(model: Group) {
    const gates: Hinge[] = []
    for (const node of model.children) {
        const { movara, yaw, side, length } = node.userData
        if (
            movara !== 'gate' ||
            !Number.isFinite(yaw) ||
            (side !== 1 && side !== -1) ||
            !Number.isFinite(length) ||
            length < 1 ||
            length > 12
        )
            continue
        gates.push({
            node,
            yaw,
            side,
            length,
            u: Math.cos(yaw),
            v: Math.sin(yaw),
            world: node.getWorldPosition(new Vector3()),
        })
    }
    if (!gates.length) return
    return (eye: Vector3, sample?: Sample) => {
        for (const gate of gates) {
            if (gate.world.distanceToSquared(eye) > 240 ** 2) continue
            const fraction = sample ? clearance(gate, sample.to.snapshot.entities, sample) : 0
            gate.node.rotation.set(0, gate.yaw, gate.side * 1.495 * fraction, 'YXZ')
        }
    }
}
