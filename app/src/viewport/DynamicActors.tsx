import { demo } from '@/wasm/transport'
import { initInstanceColors } from './instanceColors'
import { usePreferences } from '@/store/preferences'
import { ModelLibrary, type BikeFit } from './models'
import { curbHeight } from './surfaces'
import { recorder } from '@/store/recorder'
import { useEffect, useMemo, useRef, useState } from 'react'
import { extend, useFrame, type ThreeEvent } from '@react-three/fiber'
import { VehicleGeometry } from './VehicleGeometry'
import {
    SpotLight,
    MathUtils,
    DataTexture,
    LinearFilter,
    Matrix4,
    Color,
    DoubleSide,
    DynamicDrawUsage,
    InstancedMesh,
    Object3D,
    Vector3,
} from 'three'
import type { EntitySnapshot, RoadHazard } from '@/generated'
import { toEuler, toThree } from '@/lib/coords'
import { hasContact } from '@/store/frameBuffer'
import { sky } from './weather'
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
    lamp: 10,
    // A detailed rider has a torso, eight limb segments, hips, head, helmet and two hands.
    limb: 9,
    head: 5,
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
const jerseys = ['#187f92', '#b94c34', '#3361a0', '#ce8521', '#594c84'].map((c) => new Color(c))
const deliveryYellow = new Color('#e5a326')
const sharedBlue = new Color('#1fa5cb')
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
    helmet: new Color('#e5b342'),
    skin: new Color('#bf8866'),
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
        initInstanceColors(mesh)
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
    car(e: EntitySnapshot, blink: boolean, travel: number, steering: number, lowBeam: boolean) {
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
            e.brake_light ? red : lowBeam ? runningLight : colors.tail,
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
                e.brake_light ? red : lowBeam ? runningLight : colors.tail,
                -0.505 * l,
                0.47 * h,
                side * 0.3 * w,
                0.044,
                0.056,
                0.24 * w,
            )
            this.add(
                'lamp',
                lowBeam ? whiteLight : colors.headlight,
                0.496 * l,
                0.466 * h,
                side * 0.285 * w,
                0.042,
                0.052,
                0.25 * w,
            )
            if (e.reverse_light)
                this.add(
                    'lamp',
                    whiteLight,
                    -0.505 * l,
                    0.41 * h,
                    side * 0.27 * w,
                    0.046,
                    0.046,
                    0.13,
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
    bikeDetails(e: EntitySnapshot) {
        const kind = e.rider?.kind
        if (kind === 'DeliveryBike') {
            this.add('trim', deliveryYellow, -0.58, 1, 0, 0.44, 0.44, 0.51)
            this.add('trim', dark, -0.58, 1.15, 0, 0.46, 0.044, 0.53)
            this.add('trim', whiteLight, -0.806, 1, 0, 0.012, 0.04, 0.42)
        } else if (kind === 'SharedBike') {
            this.add('trim', sharedBlue, 0.62, 0.81, 0, 0.28, 0.23, 0.37)
        }
        if (kind === 'DeliveryBike' || kind === 'ElectricBike')
            this.add('trim', dark, -0.13, 0.46, 0, 0.19, 0.36, 0.16)
    }
    rider(e: EntitySnapshot, travel: number, { seat, hand, crank }: BikeFit) {
        const phase = (travel * 2 * Math.PI) / 3.7,
            shirt = e.rider?.kind === 'DeliveryBike' ? deliveryYellow : jerseys[e.id % jerseys.length]
        const x = seat.x + 0.065,
            y = seat.y + 0.025
        const shoulder = x + 0.286,
            top = y + 0.4
        this.add('head', dark, x - 0.028, y, 0, 0.255, 0.205, 0.35)
        this.add('limb', shirt, (x + shoulder) / 2, (y + top) / 2, 0, 0.268, 0.55, 0.38, 0, -0.62)
        this.add('head', colors.skin, shoulder + 0.08, top + 0.118, 0, 0.202, 0.254, 0.207)
        this.add('head', colors.helmet, shoulder + 0.073, top + 0.205, 0, 0.275, 0.16, 0.236)
        const limb = (
            x1: number,
            y1: number,
            x2: number,
            y2: number,
            z: number,
            r: number,
            color: Color,
            endZ = z,
        ) => {
            const planar = Math.hypot(x2 - x1, y2 - y1)
            this.add(
                'limb',
                color,
                (x1 + x2) / 2,
                (y1 + y2) / 2,
                (z + endZ) / 2,
                r,
                Math.hypot(planar, endZ - z) + 0.033,
                r,
                Math.atan2(endZ - z, planar),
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
            limb(elbow, mid, hand.x, hand.y, z, 0.085, colors.skin, side * Math.abs(hand.z))
            this.add('head', dark, hand.x, hand.y, side * Math.abs(hand.z), 0.09, 0.1, 0.088)
        }
    }
    person(e: EntitySnapshot, travel: number) {
        const bike = e.kind === 'Cyclist'
        const length = e.height * 0.79
        const phase = (travel * 2 * Math.PI) / (bike ? 3.7 : length)
        const h = e.height,
            hip = bike ? 0.86 : 0.51 * h
        const shirt = e.rider?.kind === 'DeliveryBike' ? deliveryYellow : jerseys[e.id % jerseys.length]
        const amplitude = bike
            ? Math.min(1.45, Math.max(0, e.speed) / 1.25)
            : MathUtils.smoothstep(e.speed, 0.03, 0.24)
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
            // A planted foot moves back exactly as far as the root advances.
            const cycle = (travel / length + (side < 0 ? 0.5 : 0)) % 1
            const flight = Math.max(0, cycle * 2 - 1)
            const footX = bike
                ? 0.12 * swing
                : amplitude *
                  length *
                  (cycle <= 0.5 ? 0.25 - cycle : -0.25 + 0.5 * MathUtils.smoothstep(flight, 0, 1))
            const footY = bike
                ? 0.34 + side * 0.125 * Math.cos(phase)
                : 0.06 + 0.11 * amplitude * Math.sin(Math.PI * flight)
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
                this.add('head', dark, 0.455, hip - 0.08, side * 0.213, 0.097, 0.092, 0.09)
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

const whiteLight = new Color(4, 4.4, 5)
const simpleLamp = new Vector3(0.5, 0.466, 0.285)
const runningLight = new Color(1.36, 0.008, 0.003)

// Keep a fixed light budget even in heavy traffic. Both beams illuminate the
// road and other actors. Distant cars retain their luminous lenses.
function lowBeams() {
    // Angular intensity profile in projector space. Spread across the lane,
    // attenuate near the bumper and cut off above the dipped beam.
    const pixels = new Uint8Array(128 * 128 * 4)
    for (let y = 0; y < 128; y++) {
        const v = (y - 63.5) / 64
        const vertical = v < 0 ? 1 / (1 + (v / 0.108) ** 2) : Math.exp(-((v / 0.068) ** 2))
        for (let x = 0; x < 128; x++) {
            const u = (x - 63.5) / 64
            const power = Math.round(255 * vertical * Math.exp(-3.9 * u * u))
            pixels.set([power, power, power, 255], (y * 128 + x) * 4)
        }
    }
    const profile = new DataTexture(pixels, 128, 128)
    profile.minFilter = profile.magFilter = LinearFilter
    profile.needsUpdate = true
    const cars = [0, 1].map(() => ({
        distance: Infinity,
        pose: new Matrix4(),
        front: 0,
        width: 0,
        height: 0,
        lights: sides.map(() => {
            const lamp = new SpotLight(0xe3eeff, 0, 38, 0.58, 1, 1.4)
            lamp.map = profile
            return lamp
        }),
    }))
    return {
        dispose: () => profile.dispose(),
        nodes: cars.flatMap((c) => c.lights.flatMap((light) => [light, light.target])),
        reset() {
            for (const c of cars) {
                c.distance = Infinity
                for (const light of c.lights) light.intensity = 0
            }
        },
        add(
            root: Object3D,
            length: number,
            width: number,
            height: number,
            distance: number,
            origin = simpleLamp,
        ) {
            if (distance > 60 * 60) return
            const c = cars[0].distance > cars[1].distance ? cars[0] : cars[1]
            if (distance >= c.distance) return
            c.pose.copy(root.matrix)
            c.distance = distance
            c.front = length * origin.x + 0.035
            c.width = width * origin.z
            c.height = height * origin.y
        },
        aim() {
            for (const c of cars) {
                if (!Number.isFinite(c.distance)) continue
                for (let i = 0; i < 2; i++) {
                    const lamp = c.lights[i]
                    const z = sides[i] * c.width
                    lamp.position.set(c.front, c.height, z).applyMatrix4(c.pose)
                    lamp.target.position.set(c.front + 14, -0.29, z * 1.45).applyMatrix4(c.pose)
                    lamp.intensity = 120 * Math.min(1, (3600 - c.distance) / 1800)
                }
            }
        },
    }
}

export function DynamicActors({ center, active }: { center: Vector3; active: boolean }) {
    const quality = usePreferences((s) => s.modelQuality)
    const running = useUI((s) => s.mode === 'drive' || s.mode === 'simulate')
    const [models, setModels] = useState<ModelLibrary>()
    useEffect(() => {
        if (demo || quality !== 'auto' || !running) {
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
    const beams = useMemo(lowBeams, [])
    useEffect(() => () => beams.dispose(), [beams])
    const actors = useMemo(() => new Actors(), [])
    const [limit, setLimit] = useState(128)
    const requested = useRef(limit)
    const refs = useMemo(
        () => keys.map((key) => (mesh: InstancedMesh | null) => actors.bind(key, mesh)),
        [actors],
    )
    useFrame(({ clock, camera }) => {
        if (!active) return
        const mode = useUI.getState().mode
        const sample =
            mode === 'simulate' || mode === 'drive' ? sampleForRender(clock.elapsedTime) : undefined
        for (const m of actors.meshes.values()) m.count = 0
        beams.reset()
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
        const weather = sky
        const lowBeam =
            weather.sun_elevation_deg < 10 || weather.fog_visibility_m < 180 || weather.rain >= 0.5
        const ego = entities.find((e) => e.id === to.ego_entity_id)?.pose.position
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
            const b = recorder.phase(to, k) ?? 0
            const start = a === e ? b : (recorder.phase(from, i) ?? b)
            const travel = start + (b - start) * alpha
            const detailed =
                models?.show(
                    e,
                    root,
                    travel,
                    a.steering_angle + (e.steering_angle - a.steering_angle) * alpha,
                    time,
                    camera.position,
                    lowBeam,
                    blink,
                    !!ego &&
                        (ego.x - e.pose.position.x) ** 2 + (ego.y - e.pose.position.y) ** 2 <=
                            25 ** 2,
                ) ?? false
            if (e.kind === 'Cyclist' || e.kind === 'Pedestrian') {
                const bike = detailed && models?.bikeFit(e.id)
                if (e.rider) actors.bikeDetails(e)
                if (bike) actors.rider(e, travel, bike)
                else if (!detailed) actors.person(e, travel)
            } else if (!detailed)
                actors.car(
                    e,
                    blink,
                    travel,
                    a.steering_angle + (e.steering_angle - a.steering_angle) * alpha,
                    lowBeam,
                )
            if (lowBeam && 'Rectangle' in e.footprint && e.kind !== 'Cyclist') {
                const { length, width } = e.footprint.Rectangle
                const tracked = following && e.id === (selection ?? to.ego_entity_id)
                beams.add(
                    root,
                    length,
                    width,
                    e.height,
                    tracked ? 0 : root.position.distanceToSquared(camera.position),
                    models?.headlight(e.id),
                )
            }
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

        beams.aim()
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
            {beams.nodes.map((node) => (
                <primitive key={node.uuid} object={node} />
            ))}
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
                        selectEntity(event.object.userData.actor, event.nativeEvent.detail)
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
                        selectEntity(id, event.nativeEvent.detail)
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
