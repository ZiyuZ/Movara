import {
    BoxGeometry,
    Group,
    type Object3D,
    MathUtils,
    Mesh,
    MeshStandardMaterial,
    type AnimationMixer,
    type AnimationClip,
    Vector3,
} from 'three'

const { smoothstep, lerp } = MathUtils

// The stock GLBs store the left front door triangles at the end of each
// material's index buffer. Keep the usual single draw until someone gets out.
// Never change the draw ranges of a fleet's shared geometry.
function frontDoor(body: Object3D) {
    const seat = body.getObjectByName('DriverSeat')
    if (!seat?.userData.hinge) return
    const hinge = new Group()
    hinge.position.fromArray(seat.userData.hinge)
    const restore: (() => void)[] = []
    for (const part of body.children) {
        const start = part.userData.doorStart
        if (!(part instanceof Mesh) || typeof start !== 'number') continue
        const original = part.geometry
        const moving = part.clone(false)
        moving.position.sub(hinge.position)
        moving.geometry = original.clone()
        moving.geometry.setDrawRange(start, original.index.count - start)
        hinge.add(moving)
        part.geometry = original.clone()
        part.geometry.setDrawRange(0, start)
        restore.push(() => {
            moving.geometry.dispose()
            part.geometry.dispose()
            part.geometry = original
        })
    }
    const [width, sill, belt] = seat.userData.lining
    const trim = new MeshStandardMaterial({ color: 0x292c30, roughness: 0.8 })
    const box = new BoxGeometry()
    function pad(parent: Object3D, center: [number, number, number], size: [number, number, number]) {
        const piece = new Mesh(box, trim)
        piece.position.set(...center)
        piece.scale.set(...size)
        parent.add(piece)
        return piece
    }
    pad(
        hinge,
        [-width / 2, (belt + sill) / 2 - 0.035, 0.085],
        [width - 0.045, belt - sill - 0.09, 0.064],
    )
    pad(hinge, [-width * 0.57, sill + 0.31, 0.156], [width * 0.65, 0.065, 0.09])
    // Close the exposed edges of the footwell on the fixed side of the hinge.
    const cabin = new Group()
    cabin.position.x = hinge.position.x
    const half = -hinge.position.z
    pad(cabin, [-width / 2, sill + 0.025, -half + 0.17], [width, 0.12, 0.24])
    pad(cabin, [-width / 2, sill + 0.045, half - 0.18], [width, 0.18, 0.15])
    pad(cabin, [-0.04, (belt + sill) / 2, 0], [0.08, belt - sill, 2 * half - 0.2])
    body.add(cabin)
    body.add(hinge)
    return {
        hinge,
        dispose() {
            hinge.removeFromParent()
            cabin.removeFromParent()
            for (const reset of restore) reset()
            box.dispose()
            trim.dispose()
        },
    }
}

// These gestures share the locomotion mixer's skeleton. Only the two stopped
// drivers need the additional actions; all timings are relative to the replay cue.
export function exitCar(
    car: Group,
    seat: Group,
    person: Group,
    width: number,
    body: Object3D,
    mixer: AnimationMixer,
    clips: AnimationClip[],
) {
    const space = new Group()
    space.scale.divide(car.scale)
    const door = frontDoor(body)
    space.add(person)
    car.add(space)
    const [stand, talk, listen] = ['stand', 'talk', 'listen'].map((name) =>
        mixer.clipAction(clips.find((c) => c.name === name)!).play(),
    )
    const hip = seat.getObjectByName('crl_hips__C')!
    const origin = space.worldToLocal(hip.getWorldPosition(new Vector3()))
    return {
        update(
            elapsed: number,
            rear: boolean,
            walk: (speed: number, meters: number, time: number, scale: number, weight: number) => void,
        ) {
            const t = elapsed - (rear ? 0 : 0.26)
            const open = smoothstep(t, 0.1, 0.9) - smoothstep(t, 2.14, 2.74)
            if (door) door.hinge.rotation.y = -1.12 * open
            seat.visible = t < 0.45
            person.visible = !seat.visible
            if (!person.visible) return

            const pivot = smoothstep(t, 0.45, 1.32)
            const rise = MathUtils.clamp((t - 1.07) / 1.12, 0, 1)
            const turn = smoothstep(t, 1.95, 2.75)
            stand.time = rise * (stand.getClip().duration - 1e-5)
            stand.weight = 1 - smoothstep(t, 1.89, 2.36)
            const exitX = -0.1
            const end = rear ? 1.55 : -1.55
            const length = Math.abs(end - exitX)
            const progress = MathUtils.clamp((t - 2.22) / 1.62, 0, 1)
            const along = smoothstep(progress, 0, 1)
            person.position.set(
                lerp(origin.x, exitX, pivot) + (end - exitX) * along,
                (origin.y - 0.5) * (1 - pivot),
                lerp(origin.z, -width / 2 - 0.27, pivot) - 0.8 * smoothstep(t, 1.42, 2.48),
            )
            person.rotation.y = pivot * Math.PI / 2 + (rear ? -1 : 1) * 1.49 * turn

            const exchange = smoothstep(t, 3.45, 4.02)
            const reply = smoothstep(elapsed, 5.92, 6.54)
            talk.weight = exchange * (rear ? 1 - reply : reply)
            listen.weight = exchange - talk.weight
            talk.time = Math.max(0, elapsed - (rear ? 3.61 : 5.98)) % talk.getClip().duration
            listen.time = t % listen.getClip().duration
            walk(
                (6 * progress * (1 - progress) * length) / 1.62,
                along * length,
                t,
                person.scale.y,
                1 - stand.weight - exchange,
            )
        },
        dispose() {
            seat.visible = true
            space.removeFromParent()
            door?.dispose()
        },
    }
}
