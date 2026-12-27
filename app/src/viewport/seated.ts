import { MathUtils, Group, Object3D, Quaternion, Vector3 } from 'three'
import { clone } from 'three/addons/utils/SkeletonUtils.js'
import type { BikeFit } from './models'

// Solve in the vehicle's metre frame. Capture bind axes before attaching the
// person to a moving vehicle so world heading never enters a joint rotation.
const position = (node: Object3D) => node.getWorldPosition(new Vector3())
const rotation = (node: Object3D) => node.getWorldQuaternion(new Quaternion())
function limb(upper: Object3D, lower: Object3D, end: Object3D, bend: Vector3) {
    const origin = position(upper)
    const first = position(lower).sub(origin),
        second = position(end).sub(position(lower))
    const a = first.length(),
        b = second.length()
    first.normalize()
    second.normalize()
    const parent = rotation(upper.parent!).invert()
    const restA = rotation(upper),
        restB = rotation(lower),
        restEnd = rotation(end)
    const axis = new Vector3(),
        joint = new Vector3(),
        dir = new Vector3()
    const qa = new Quaternion(),
        qb = new Quaternion()
    return (target: Vector3, orientation = restEnd) => {
        axis.subVectors(target, origin)
        const d = MathUtils.clamp(axis.length(), Math.abs(a - b) + 1e-5, a + b - 1e-5)
        axis.normalize()
        const along = Math.min(a, (d * d + a * a - b * b) / (2 * d))
        joint
            .copy(bend)
            .addScaledVector(axis, -axis.dot(bend))
            .setLength(Math.sqrt(Math.max(0, a * a - along * along)))
            .addScaledVector(axis, along)
        qa.setFromUnitVectors(first, dir.copy(joint).normalize()).multiply(restA)
        qb.setFromUnitVectors(
            second,
            dir.copy(axis).multiplyScalar(d).sub(joint).normalize(),
        ).multiply(restB)
        upper.quaternion.copy(parent).multiply(qa)
        lower.quaternion.copy(qa.invert()).multiply(qb)
        end.quaternion.copy(qb.invert()).multiply(orientation)
    }
}

export function seated(scene: Group, angle: number, bike?: BikeFit) {
    const root = new Group()
    const body = clone(scene)
    body.rotation.y = angle
    root.add(body)
    const bone = (name: string) => body.getObjectByName('crl_' + name)!
    const hips = bone('hips__C'),
        head = bone('Head__C')
    const lean = bike?.lean ?? (bike ? (bike.seat.y > bike.hand.y ? -0.83 : -0.53) : 0.1)
    const neck = bone('neck__C')
    const neckRest = rotation(neck)
    root.rotation.z = lean
    // Fit the rider to the bottom of the crank stroke, including shorter rigs.
    if (bike) {
        const thigh = position(bone('thigh__L'))
        const knee = position(bone('leg__L'))
        const leg = thigh.distanceTo(knee) + knee.distanceTo(position(bone('foot__L')))
        const stroke = Math.hypot(bike.seat.x + 0.13 - bike.crank.x, bike.seat.y - bike.crank.y)
        const reach = stroke + bike.left.distanceTo(bike.crank) - 0.04
        root.scale.setScalar(MathUtils.clamp(reach / (leg * 0.96), 0.95, 1.16))
    } else root.scale.setScalar(0.94)
    neck.quaternion.copy(rotation(neck.parent!).invert()).multiply(neckRest)
    const anchor = bike
        ? bike.seat.clone().add(new Vector3(0.045, 0.104, 0))
        : new Vector3(0, -0.065, 0)
    root.position.subVectors(anchor, position(bike ? hips : head))
    const sway = new Group()
    const inverse = new Quaternion()
    const limbs: ((c: number, s: number, stop: number) => void)[] = []
    const lateral = new Vector3(0, 0, 1)
    const local = (v: Vector3) => v.sub(sway.position).applyQuaternion(inverse)
    for (const side of [-1, 1]) {
        const joint = (name: string) => bone(name + (side < 0 ? '__L' : '__R'))
        const wrist = joint('hand')
        const arm = limb(joint('arm'), joint('foreArm'), wrist, new Vector3(-0.25, -1, side * 0.38))
        const grip = bike
            ? new Vector3(bike.hand.x, bike.hand.y, side * Math.abs(bike.hand.z))
            : new Vector3(0.36, -0.28, side * 0.166)
        const palm = position(joint('handMiddle')).sub(position(wrist)).normalize()
        const handRotation = new Quaternion()
            .setFromUnitVectors(palm, new Vector3(1, -0.3, -side * 0.1).normalize())
            .multiply(rotation(wrist))
        grip.add(new Vector3(-0.072, 0.025, 0))
        arm(grip, handRotation)
        const foot = joint('foot')
        const leg = limb(joint('thigh'), joint('leg'), foot, new Vector3(1, bike ? 0 : 1, 0))
        const footRotation = new Quaternion()
            .setFromAxisAngle(new Vector3(0, 0, 1), -lean)
            .multiply(rotation(foot))
        const target = new Vector3(0.56, -0.87, side * 0.13)
        if (!bike) leg(target, footRotation)
        else {
            const pedal = side < 0 ? bike.left : bike.right
            const { crank } = bike
            const x = pedal.x - crank.x,
                y = pedal.y - crank.y
            const ankle = new Vector3()
            const tilt = new Quaternion()
            const orientation = new Quaternion()
            const ground = new Vector3(crank.x + 0.06, 0.09, -0.26)
            limbs.push((c, s, stop) => {
                arm(local(target.copy(grip)), orientation.copy(inverse).multiply(handRotation))
                // The ball of the foot follows the pedal, the heel rises at the bottom.
                const drop = s * x - c * y
                tilt.setFromAxisAngle(lateral, (-0.09 - 0.8 * drop) * (1 - stop))
                ankle.set(-0.085, 0.098, 0).applyQuaternion(tilt)
                target.set(crank.x + c * x + s * y, crank.y - drop, pedal.z + side * 0.042).add(ankle)
                if (side < 0) target.lerp(ground, stop)
                leg(local(target), orientation.copy(inverse).multiply(tilt).multiply(footRotation))
            })
        }
    }
    if (!bike) return { root }
    sway.add(root)
    return {
        root: sway,
        pedal(phase: number, speed: number) {
            const c = Math.cos(phase)
            const s = Math.sin(phase)
            const effort = bike.lean === undefined ? MathUtils.smoothstep(speed, 0.2, 3) : 0
            const stop = 1 - MathUtils.smoothstep(speed, 0.05, 0.95)
            // Transfer weight over the downstroke and step off the saddle at a stop.
            sway.rotation.set(0.043 * c * effort, 0.023 * s * effort, 0.016 * s * c * effort)
            inverse.copy(sway.quaternion).invert()
            sway.position.copy(anchor).applyQuaternion(sway.quaternion).negate().add(anchor)
            sway.position.x += (bike.lean === undefined ? 0.165 : 0.043) * stop
            sway.position.y -= (bike.lean === undefined ? 0.156 : 0.018) * stop
            sway.position.z -= 0.046 * stop
            for (const solve of limbs) solve(c, s, stop)
        },
    }
}
