import { Group, Object3D, Quaternion, Vector3 } from 'three'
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
        const d = Math.max(0.001, axis.length())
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
            dir.subVectors(target, origin).sub(joint).normalize(),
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
    const lean = bike ? (bike.seat.y > bike.hand.y ? -0.83 : -0.53) : 0.1
    const neck = bone('neck__C')
    const neckRest = rotation(neck)
    root.rotation.z = lean
    root.scale.setScalar(bike ? 1 : 0.94)
    neck.quaternion.copy(rotation(neck.parent!).invert()).multiply(neckRest)
    const anchor = bike
        ? bike.seat.clone().add(new Vector3(0.045, 0.145, 0))
        : new Vector3(0, -0.065, 0)
    root.position.copy(anchor.sub(position(bike ? hips : head)))
    const legs: ((c: number, s: number) => void)[] = []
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
        arm(grip.add(new Vector3(-0.072, 0.025, 0)), handRotation)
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
            legs.push((c: number, s: number) => {
                target.set(crank.x + c * x + s * y - 0.075, crank.y + c * y - s * x + 0.09, pedal.z)
                leg(target, footRotation)
            })
        }
    }
    return {
        root,
        pedal: bike
            ? (phase: number) => {
                  const c = Math.cos(phase),
                      s = Math.sin(phase)
                  for (const leg of legs) leg(c, s)
              }
            : undefined,
    }
}
