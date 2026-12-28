import { expect, test } from 'bun:test'
import { Group, Object3D, Vector3 } from 'three'
import { barrierArms } from '../src/viewport/barrierArms'
import type { Sample } from '../src/viewport/pose'

test('adjacent barrier arms respond to a car at grade, including reverse seek and lane changes', () => {
    const model = new Group()
    model.position.set(-385, 0, 101)
    const eye = new Vector3(15, 1.6, 0)
    const gate = (side: number) => {
        const arm = new Object3D()
        arm.position.set(385, 1.1, -101 + 3.49 * side)
        arm.userData = { movara: 'gate', yaw: Math.PI / 2, side, length: 3.27 }
        model.add(arm)
        return arm
    }
    const right = gate(-1),
        left = gate(1),
        invalid = gate(-2)
    const update = barrierArms(model)!
    function sample(x: number, y = 102.75, z = 0, kind = 'EgoVehicle', length = 5) {
        const car = {
            id: 3,
            kind,
            motion_status: 'Active',
            pose: { position: { x, y, z } },
            footprint: { Rectangle: { length, width: 1.86 } },
        }
        return { to: { snapshot: { entities: [car] } }, alpha: 1 } as unknown as Sample
    }
    function tip(arm: Object3D) {
        return arm.localToWorld(new Vector3(arm.userData.side * 3.27, 0, 0))
    }
    for (const s of [sample(409), sample(385, 102.75, 7), sample(385, 102.75, 0, 'Cyclist')]) {
        update(eye, s)
        expect(tip(right).y).toBeCloseTo(1.1)
    }
    update(eye, sample(385))
    expect(tip(right).y).toBeGreaterThan(4.3)
    expect(tip(left).y).toBeCloseTo(1.1)
    expect(tip(invalid).y).toBeCloseTo(1.1)
    update(eye, sample(385, 101))
    expect(tip(right).y).toBeGreaterThan(4.3)
    expect(tip(left).y).toBeGreaterThan(4.3)
    update(eye, sample(378, 102.75, 0, 'BackgroundVehicle', 11))
    expect(tip(right).y).toBeGreaterThan(4.3)
    update(eye, sample(369))
    expect(tip(right).y).toBeCloseTo(1.1)
    update(eye, sample(396))
    const halfway = tip(right)
    expect(halfway.y).toBeGreaterThan(1.2)
    expect(halfway.y).toBeLessThan(4.29)
    expect(halfway.x).toBeCloseTo(0)
    update(eye, { ...sample(395), from: sample(397).to, alpha: 0.5 })
    expect(tip(right).y).toBeCloseTo(halfway.y)
    update(eye)
    expect(tip(right).y).toBeCloseTo(1.1)
})
