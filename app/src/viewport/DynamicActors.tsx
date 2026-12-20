import { usePreferences } from '@/store/preferences'
import { ModelLibrary, type BikeFit, type Lamps } from './models'
import { curbHeight } from './surfaces'
import { recorder } from '@/store/recorder'
import { useEffect, useMemo, useRef, useState } from 'react'
import { extend, useFrame, type ThreeEvent } from '@react-three/fiber'
import { VehicleGeometry } from './VehicleGeometry'
import { Color, DoubleSide, DynamicDrawUsage, InstancedMesh, Object3D, type Vector3 } from 'three'
import type { EntitySnapshot, RoadHazard } from '@/generated'
import { toEuler, toThree } from '@/lib/coords'
import { hasContact } from '@/store/frameBuffer'
import { selectEntity, useCamera } from '@/store/camera'
import { useUI } from '@/store/uiStore'
import { interpolate, sampleForRender } from './pose'

const Shell = extend(VehicleGeometry)
const parts = {
    body: <Shell args={['body']} />,
    cabin: <Shell args={['glass']} />,
    trim: <boxGeometry />,
    wheel: <cylinderGeometry args={[0.5, 0.5, 1, 16]} />,
    lamp: <boxGeometry />,
    limb: <cylinderGeometry args={[0.5, 0.39, 1, 7]} />,
    head: <dodecahedronGeometry args={[0.5]} />,
    tire: <torusGeometry args={[0.46, 0.04, 5, 20]} />,
    cone: <cylinderGeometry args={[0.08, 0.5, 1, 10]} />,
    rubble: <dodecahedronGeometry args={[0.5]} />,
    halo: <ringGeometry args={[0.957, 1, 64]} />,
}
type Part = keyof typeof parts
const keys = Object.keys(parts) as Part[]
const capacity = {
    body: 1,
    cabin: 1,
    trim: 28,
    wheel: 8,
    lamp: 8,
    // A detailed rider has a torso, eight limb segments, head, helmet and two hands.
    limb: 9,
    head: 4,
    tire: 2,
    cone: 1,
    rubble: 1,
    halo: 1,
}
const paints = [
    '#bcc9d1',
    '#475f79',
    '#737e89',
    '#e2e7eb',
    '#556b76',
    '#414854',
    '#91a3b6',
    '#586575',
].map((c) => new Color(c))
const sides = [-1, 1]
const amberReflector = new Color('#ffc45d')
const dark = new Color('#192431'),
    tire = new Color('#16191d')
const red = new Color(11, 0.08, 0.01),
    amber = new Color(6, 2, 0.012)
const alert = new Color(1, 0.035, 0.01),
    selected = new Color(0.05, 1, 0.84)

const colors = {
    egoPaint: new Color('#0895cb'),
    plate: new Color('#e4e1d1'),
    tail: new Color('#7f161f'),
    headlight: new Color('#e6f5ff'),
    helmet: new Color('#8296ac'),
    skin: new Color('#bd9e87'),
    bikeFrame: new Color('#477599'),
    cone: new Color('#ff6615'),
    band: new Color('#fffbe2'),
    debris: new Color('#88482c'),
    pothole: new Color('#242328'),
    cargo: new Color('#de8226'),
    egoRing: new Color('#32bcf5'),
}
class Actors {
    meshes = new Map<Part, InstancedMesh>()
    ids = new Map<Part, number[]>()
    root = new Object3D()
    piece = new Object3D()

    id = 0
    bind(key: Part, mesh: InstancedMesh | null) {
        if (!mesh) {
            this.meshes.delete(key)
            return
        }
        mesh.count = 0
        mesh.instanceMatrix.setUsage(DynamicDrawUsage)
        this.meshes.set(key, mesh)
        this.ids.set(key, [])
    }
    add(
        part: Part,
        color: Color,
        x: number,
        y: number,
        z: number,
        w: number,
        h: number,
        d: number,
        roll = 0,
        tilt = 0,
        turn = 0,
    ) {
        const mesh = this.meshes.get(part)
        if (!mesh || mesh.count >= mesh.instanceMatrix.count) return
        const p = this.piece
        p.position.set(x, y, z)
        p.scale.set(w, h, d)
        p.rotation.set(roll, turn, tilt, 'YZX')
        p.updateMatrix()
        p.matrix.premultiply(this.root.matrix)
        const index = mesh.count++
        mesh.setMatrixAt(index, p.matrix)
        mesh.setColorAt(index, color)
        const ids = this.ids.get(part)
        if (ids) ids[index] = this.id
    }
    car(e: EntitySnapshot, blink: boolean, travel: number, steering: number) {
        if (!('Rectangle' in e.footprint)) return
        const { length: l, width: w } = e.footprint.Rectangle,
            h = e.height
        const paint = e.kind === 'EgoVehicle' ? colors.egoPaint : paints[e.id % paints.length]
        this.add('body', paint, 0, 0, 0, l, h, w)
        this.add('cabin', dark, 0, 0, 0, l, h, w)
        this.add('trim', paint, -0.076 * l, 0.971 * h, 0, 0.268 * l, 0.026 * h, 0.67 * w)
        this.add('trim', dark, 0, 0.155 * h, 0, 0.945 * l, 0.085 * h, 0.927 * w)
        this.add('trim', colors.plate, -0.499 * l, 0.34 * h, 0, 0.028, 0.106, 0.41)
        this.add('trim', dark, -0.5 * l, 0.48 * h, 0, 0.036, 0.083, 0.867 * w)
        this.add('trim', dark, 0.497 * l, 0.31 * h, 0, 0.019, 0.13, 0.69 * w)
        this.add(
            'lamp',
            e.brake_light ? red : colors.tail,
            -0.506 * l,
            0.488 * h,
            0,
            0.018,
            0.023,
            0.775 * w,
        )
        for (const side of sides) {
            for (const axle of sides) {
                const steer = axle > 0 ? steering : 0
                const spin = -travel / (h * 0.205)
                const rim = side * w * 0.069
                for (let spoke = 0; spoke < 3; spoke++) {
                    this.add(
                        'trim',
                        colors.plate,
                        axle * l * 0.32 + Math.sin(steer) * rim,
                        h * 0.205,
                        side * w * 0.465 + Math.cos(steer) * rim,
                        0.26 * h,
                        0.027,
                        0.01,
                        0,
                        spin + (spoke * Math.PI) / 3,
                        steer,
                    )
                }
                this.add(
                    'wheel',
                    tire,
                    axle * l * 0.32,
                    h * 0.205,
                    side * w * 0.465,
                    h * 0.41,
                    w * 0.117,
                    h * 0.41,
                    Math.PI / 2,
                    spin,
                    steer,
                )
                this.add(
                    'wheel',
                    paints[2],
                    axle * l * 0.32 + Math.sin(steer) * side * w * 0.06,
                    h * 0.205,
                    side * w * (0.465 + 0.06 * Math.cos(steer)),
                    h * 0.275,
                    0.018,
                    h * 0.275,
                    Math.PI / 2,
                    spin,
                    steer,
                )
            }
            this.add(
                'trim',
                paint,
                -0.079 * l,
                0.782 * h,
                side * w * 0.412,
                0.088,
                0.335 * h,
                0.028,
                -side * 0.28,
            )
            this.add('trim', dark, 0.165 * l, 0.657 * h, side * w * 0.498, 0.145, 0.085, 0.185)
            this.add('trim', dark, 0, 0.207 * h, side * w * 0.479, l * 0.5, 0.04, 0.024)
            this.add(
                'lamp',
                e.brake_light ? red : colors.tail,
                -0.505 * l,
                0.47 * h,
                side * 0.3 * w,
                0.044,
                0.056,
                0.24 * w,
            )
            this.add(
                'lamp',
                colors.headlight,
                0.496 * l,
                0.466 * h,
                side * 0.285 * w,
                0.042,
                0.052,
                0.25 * w,
            )
            if (blink && (side === -1 ? e.left_blinker : e.right_blinker)) {
                for (const end of sides)
                    this.add(
                        'lamp',
                        amber,
                        end * 0.494 * l,
                        0.47 * h,
                        side * 0.432 * w,
                        0.096,
                        0.062,
                        0.113,
                    )
            }
        }
    }
    rearLights(e: EntitySnapshot, blink: boolean, lamps?: Lamps) {
        if (!lamps || !('Rectangle' in e.footprint)) return
        const { length: l, width: w } = e.footprint.Rectangle
        const y = lamps.height * e.height
        const slope = ((lamps.outer - lamps.inner) * l) / (0.16 * w)
        for (const side of sides) {
            const angle = side * Math.atan(slope)
            if (e.brake_light)
                this.add(
                    'lamp',
                    red,
                    (-0.5 + lamps.inner) * l + slope * 0.06 * w - 0.018,
                    y,
                    side * 0.31 * w,
                    0.045,
                    0.05,
                    0.143 * w,
                    0,
                    0,
                    angle,
                )
            if (blink && (side === -1 ? e.left_blinker : e.right_blinker))
                this.add(
                    'lamp',
                    amber,
                    (-0.5 + lamps.outer) * l - 0.018,
                    y,
                    side * 0.41 * w,
                    0.05,
                    0.064,
                    0.096,
                    0,
                    0,
                    angle,
                )
        }
    }
    rider(e: EntitySnapshot, travel: number, { seat, hand, crank }: BikeFit) {
        const phase = (travel * 2 * Math.PI) / 3.7,
            shirt = paints[(e.id + 1) % paints.length]
        const x = seat.x + 0.065,
            y = seat.y + 0.025
        const shoulder = x + 0.286,
            top = y + 0.4
        this.add('limb', shirt, (x + shoulder) / 2, (y + top) / 2, 0, 0.264, 0.538, 0.4, 0, -0.62)
        this.add('head', colors.skin, shoulder + 0.08, top + 0.118, 0, 0.202, 0.254, 0.207)
        this.add('head', colors.helmet, shoulder + 0.073, top + 0.205, 0, 0.255, 0.15, 0.235)
        const limb = (
            x1: number,
            y1: number,
            x2: number,
            y2: number,
            z: number,
            r: number,
            color: Color,
        ) => {
            this.add(
                'limb',
                color,
                (x1 + x2) / 2,
                (y1 + y2) / 2,
                z,
                r,
                Math.hypot(x1 - x2, y1 - y2) + 0.033,
                r,
                0,
                -Math.atan2(x2 - x1, y2 - y1),
            )
        }
        for (const side of sides) {
            const footX = crank.x + side * 0.179 * Math.cos(phase) - 0.042
            const footY = crank.y - side * 0.179 * Math.sin(phase) + 0.065
            const reach = Math.hypot(footX - x, y - footY)
            const bend = Math.sqrt(Math.max(0, 0.452 ** 2 - reach ** 2 * 0.25))
            const kneeX = (x + footX) / 2 + (bend * (y - footY)) / reach
            const kneeY = (y + footY) / 2 + (bend * (footX - x)) / reach
            limb(x, y, kneeX, kneeY, 0.113 * side, 0.157, dark)
            limb(kneeX, kneeY, footX, footY, 0.113 * side, 0.11, dark)
            this.add('trim', tire, footX + 0.044, footY, 0.114 * side, 0.224, 0.09, 0.105)
            const elbow = shoulder - 0.024,
                mid = (top + hand.y) / 2 - 0.052,
                z = side * 0.164
            limb(shoulder, top, elbow, mid, z, 0.115, shirt)
            limb(elbow, mid, hand.x, hand.y, z, 0.084, shirt)
            this.add('head', dark, hand.x, hand.y, side * hand.z, 0.09, 0.1, 0.088)
        }
    }
    person(e: EntitySnapshot, phase: number) {
        const bike = e.kind === 'Cyclist'
        const travel = phase
        if (bike) phase = (travel * 2 * Math.PI) / 3.7
        const h = e.height,
            hip = bike ? 0.86 : 0.51 * h
        const shirt = paints[(e.id + 1) % paints.length]
        const amplitude = Math.min(1.45, Math.max(0, e.speed) / 1.25)
        const stride = Math.sin(phase) * amplitude
        const x = bike ? 0.24 : 0.025
        this.add('head', colors.skin, x, hip + 0.4 * h, 0, 0.21, 0.267, 0.207)
        this.add(
            'head',
            bike ? colors.helmet : dark,
            x - 0.017,
            hip + 0.445 * h,
            0,
            0.24,
            0.164,
            0.224,
        )
        this.add(
            'limb',
            shirt,
            bike ? 0.1 : 0,
            hip + 0.16 * h,
            0,
            0.29,
            0.34 * h,
            0.45,
            0,
            bike ? -0.36 : -0.04,
        )
        for (const side of sides) {
            const z = side * 0.105
            const swing = stride * side
            const footX = bike ? 0.12 * swing : 0.28 * swing
            const footY = bike
                ? 0.34 + side * 0.125 * Math.cos(phase)
                : 0.06 + 0.085 * amplitude * Math.max(0, side * Math.cos(phase))
            const knee = footX * 0.5 + (bike ? 0.244 : 0.05)
            const mid = (hip + footY) * 0.5
            this.add(
                'limb',
                dark,
                knee * 0.5,
                (hip + mid) * 0.5,
                z,
                0.162,
                Math.hypot(knee, hip - mid) + 0.035,
                0.156,
                0,
                Math.atan2(knee, hip - mid),
            )
            this.add(
                'limb',
                dark,
                (knee + footX) * 0.5,
                (mid + footY) * 0.5,
                z,
                0.124,
                Math.hypot(footX - knee, mid - footY) + 0.02,
                0.129,
                0,
                Math.atan2(footX - knee, mid - footY),
            )
            this.add('trim', tire, footX + 0.048, footY, z, 0.224, 0.091, 0.105)
            this.add(
                'limb',
                shirt,
                bike ? 0.29 : -swing * 0.11,
                hip + 0.15,
                side * 0.213,
                0.106,
                0.335 * h,
                0.115,
                0,
                bike ? 0.58 : -swing * 0.4,
            )
            if (bike) {
                const spin = -travel / 0.34
                this.add('tire', tire, side * 0.53, 0.34, 0, 0.68, 0.68, 0.68, 0, spin)
                for (let spoke = 0; spoke < 5; spoke++)
                    this.add(
                        'trim',
                        paints[0],
                        side * 0.53,
                        0.34,
                        0,
                        0.615,
                        0.008,
                        0.008,
                        0,
                        spin + (spoke * Math.PI) / 5,
                    )
                this.add(
                    'trim',
                    amberReflector,
                    side * 0.53 + 0.23 * Math.cos(spin),
                    0.34 + 0.23 * Math.sin(spin),
                    0,
                    0.065,
                    0.025,
                    0.025,
                    0,
                    spin,
                )
                this.add(
                    'trim',
                    colors.bikeFrame,
                    side * 0.22,
                    0.53,
                    0,
                    0.044,
                    0.625,
                    0.045,
                    0,
                    side * 0.89,
                )
                this.add('trim', dark, side * 0.53, 0.34, 0, 0.045, 0.045, 0.103)
            }
        }
        if (bike) {
            this.add('trim', colors.bikeFrame, -0.21, 0.35, 0, 0.65, 0.055, 0.055)
            this.add('trim', colors.bikeFrame, 0.149, 0.74, 0, 0.58, 0.053, 0.057)
            this.add('trim', dark, -0.045, 0.57, 0, 0.048, 0.515, 0.049, 0, 0.28)
            this.add('trim', dark, 0.47, 0.74, 0, 0.053, 0.845, 0.06, 0, 0.18)
            this.add('trim', dark, 0.4, 1.13, 0, 0.047, 0.046, 0.56)
        }
    }
    hazard(h: RoadHazard) {
        const { length: l, width: w, height: y } = h
        switch (h.kind) {
            case 'Cone':
                this.add('cone', colors.cone, 0, y * 0.5, 0, l, y, w)
                this.add('wheel', colors.band, 0, y * 0.56, 0, l * 0.61, y * 0.19, w * 0.61)
                this.add('trim', dark, 0, 0.035, 0, l, 0.07, w)
                break
            case 'Debris':
                this.add('rubble', colors.debris, 0, y * 0.45, 0, l, y, w)
                break
            case 'Pothole':
                this.add('wheel', colors.pothole, 0, 0.012, 0, l, 0.015, w)
                break
            case 'FallenCargo':
                this.add('trim', colors.cargo, 0, y * 0.5, 0, l, y, w)
                for (const s of sides)
                    this.add('trim', dark, l * 0.28 * s, y * 0.5, 0, l * 0.055, y * 1.01, w * 1.01)
        }
    }
}

export function DynamicActors({ center }: { center: Vector3 }) {
    const quality = usePreferences((s) => s.modelQuality)
    const running = useUI((s) => s.mode === 'drive' || s.mode === 'simulate')
    const [models, setModels] = useState<ModelLibrary>()
    useEffect(() => {
        if (quality !== 'auto' || !running) {
            setModels(undefined)
            return
        }
        const library = new ModelLibrary()
        setModels(library)
        void library.start().catch(() => {
            /* Offline or no optional library. */
        })
        return () => library.dispose()
    }, [quality, running])
    const actors = useMemo(() => new Actors(), [])
    const [limit, setLimit] = useState(128)
    const requested = useRef(limit)
    const refs = useMemo(
        () => keys.map((key) => (mesh: InstancedMesh | null) => actors.bind(key, mesh)),
        [actors],
    )
    useFrame(({ clock, camera }) => {
        if (!useCamera.getState().street) return
        const mode = useUI.getState().mode
        const sample =
            mode === 'simulate' || mode === 'drive' ? sampleForRender(clock.elapsedTime) : undefined
        for (const m of actors.meshes.values()) m.count = 0
        models?.begin()
        if (!sample) return
        const { from, to, alpha } = sample
        const { entities, hazards, active_contacts } = to.snapshot
        if (entities.length + hazards.length > requested.current) {
            requested.current = 2 ** Math.ceil(Math.log2(entities.length + hazards.length))
            setLimit(requested.current)
        }
        const selection = useUI.getState().entityId
        const view = useCamera.getState().view
        const following = view === 'hood' || view === 'chase'

        const time = from.sim_time + (to.sim_time - from.sim_time) * alpha
        const blink = time % 1 < 0.52
        const previous = from.snapshot.entities
        let i = 0
        const root = actors.root
        for (let k = 0; k < entities.length; k++) {
            const e = entities[k]
            while (i < previous.length && previous[i].id < e.id) i++
            const a = previous[i]?.id === e.id ? previous[i] : e
            const pose = interpolate(a.pose, e.pose, alpha, center, root.position)
            if (e.pedestrian_behavior) {
                const lift = recorder.curbFraction(to, k)
                const start = a === e ? lift : recorder.curbFraction(from, i)
                root.position.y += curbHeight * (start + (lift - start) * alpha)
            }
            toEuler(pose, root.rotation)
            root.updateMatrix()
            actors.id = e.id
            const b = recorder.phase(to, k) ?? e.id
            const start = a === e ? b : (recorder.phase(from, i) ?? b)
            const travel = start + (b - start) * alpha
            const detailed = models?.show(e, root, travel, time, camera.position) ?? false
            if (e.kind === 'Cyclist' || e.kind === 'Pedestrian') {
                const bike = detailed && models?.bikeFit(e.id)
                if (bike) actors.rider(e, travel, bike)
                else if (!detailed) actors.person(e, travel)
            } else if (detailed) actors.rearLights(e, blink, models?.lamps(e.id))
            else
                actors.car(
                    e,
                    blink,
                    travel,
                    a.steering_angle + (e.steering_angle - a.steering_angle) * alpha,
                )
            const hit = hasContact(active_contacts, e.id)
            if (hit || (!following && (selection === e.id || e.kind === 'EgoVehicle'))) {
                const size = 'Circle' in e.footprint ? 0.72 : e.footprint.Rectangle.length * 0.64
                actors.add(
                    'halo',
                    hit ? alert : selection === e.id ? selected : colors.egoRing,
                    0,
                    0.085,
                    0,
                    size,
                    size,
                    1,
                    -Math.PI / 2,
                )
            }
        }

        models?.end()
        for (const h of hazards) {
            actors.id = 0
            toThree(h.pose.position, root.position).sub(center)
            toEuler(h.pose, root.rotation)
            root.updateMatrix()
            actors.hazard(h)
            if (hasContact(active_contacts, h.id))
                actors.add('halo', alert, 0, 0.1, 0, 1, 1, 1, -Math.PI / 2)
        }
        for (const m of actors.meshes.values()) {
            if (!m.count) continue
            m.instanceMatrix.needsUpdate = true
            if (m.instanceColor) m.instanceColor.needsUpdate = true
            m.boundingSphere = null
        }
    })
    return (
        <>
            {models && (
                <primitive
                    object={models.group}
                    dispose={null}
                    onClick={(event: ThreeEvent<MouseEvent>) => {
                        if (
                            !useCamera.getState().street ||
                            event.delta > 4 ||
                            !event.object.userData.actor
                        )
                            return
                        event.stopPropagation()
                        selectEntity(event.object.userData.actor)
                    }}
                />
            )}
            {keys.map((key, i) => (
                <instancedMesh
                    key={key}
                    name={key}
                    ref={refs[i]}
                    frustumCulled={false}
                    args={[undefined, undefined, limit * capacity[key]]}
                    castShadow={key !== 'halo' && key !== 'lamp'}
                    onClick={(event) => {
                        const id = actors.ids.get(key)?.[event.instanceId ?? -1]
                        if (!useCamera.getState().street || !id || event.delta > 4) return
                        event.stopPropagation()
                        selectEntity(id)
                    }}
                >
                    {parts[key]}
                    {key === 'lamp' || key === 'halo' ? (
                        <meshBasicMaterial side={DoubleSide} toneMapped={false} />
                    ) : (
                        <meshStandardMaterial
                            flatShading={key === 'body' || key === 'cabin'}
                            roughness={key === 'cabin' ? 0.21 : 0.59}
                            metalness={key === 'body' ? 0.24 : 0.08}
                        />
                    )}
                </instancedMesh>
            ))}
        </>
    )
}
