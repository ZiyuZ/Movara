import { useMemo, useRef, useState } from 'react'
import { extend, useFrame } from '@react-three/fiber'
import { RoundedBoxGeometry } from 'three/addons/geometries/RoundedBoxGeometry.js'
import { Color, DoubleSide, DynamicDrawUsage, InstancedMesh, Object3D, type Vector3 } from 'three'
import type { EntitySnapshot, RoadHazard } from '@/generated'
import { toEuler, toThree } from '@/lib/coords'
import { frameBuffer, hasContact } from '@/store/frameBuffer'
import { selectEntity, useCamera } from '@/store/camera'
import { useUI } from '@/store/uiStore'
import { interpolate } from './pose'

const RoundedBox = extend(RoundedBoxGeometry)
const parts = {
    body: <RoundedBox args={[1, 1, 1, 2, 0.13]} />,
    cabin: <RoundedBox args={[1, 1, 1, 2, 0.23]} />,
    trim: <boxGeometry />,
    wheel: <cylinderGeometry args={[0.5, 0.5, 1, 16]} />,
    lamp: <boxGeometry />,
    limb: <capsuleGeometry args={[0.5, 0.95, 3, 6]} />,
    head: <sphereGeometry args={[0.5, 10, 8]} />,
    tire: <torusGeometry args={[0.46, 0.04, 5, 20]} />,
    cone: <cylinderGeometry args={[0.08, 0.5, 1, 10]} />,
    rubble: <dodecahedronGeometry args={[0.5]} />,
    halo: <ringGeometry args={[0.87, 1, 48]} />,
}
type Part = keyof typeof parts
const keys = Object.keys(parts) as Part[]
const capacity = {
    body: 1,
    cabin: 1,
    trim: 9,
    wheel: 4,
    lamp: 6,
    limb: 7,
    head: 1,
    tire: 2,
    cone: 1,
    rubble: 1,
    halo: 1,
}
const paints = [
    '#d4d8d6',
    '#32517c',
    '#cf6544',
    '#ebebdf',
    '#567e88',
    '#374056',
    '#c7a669',
    '#754d54',
].map((c) => new Color(c))
const sides = [-1, 1]
const dark = new Color('#192431'),
    tire = new Color('#16191d')
const red = new Color(6, 0.018, 0.005),
    amber = new Color(5, 1.65, 0.012)
const alert = new Color(1, 0.035, 0.01),
    selected = new Color(0.05, 1, 0.84)

const colors = {
    egoPaint: new Color('#06bda5'),
    plate: new Color('#e4e1d1'),
    tail: new Color('#7f161f'),
    headlight: new Color('#fff7ce'),
    helmet: new Color('#ffd56b'),
    skin: new Color('#bb8966'),
    bikeFrame: new Color('#f4a527'),
    cone: new Color('#ff6615'),
    band: new Color('#fffbe2'),
    debris: new Color('#88482c'),
    pothole: new Color('#242328'),
    cargo: new Color('#de8226'),
    egoRing: new Color('#18d1bb'),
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
        p.rotation.set(roll, turn, tilt, 'YXZ')
        p.updateMatrix()
        p.matrix.premultiply(this.root.matrix)
        const index = mesh.count++
        mesh.setMatrixAt(index, p.matrix)
        mesh.setColorAt(index, color)
        const ids = this.ids.get(part)
        if (ids) ids[index] = this.id
    }
    car(e: EntitySnapshot, blink: boolean) {
        if (!('Rectangle' in e.footprint)) return
        const { length: l, width: w } = e.footprint.Rectangle,
            h = e.height
        const paint = e.kind === 'EgoVehicle' ? colors.egoPaint : paints[e.id % paints.length]
        this.add('body', paint, 0, h * 0.4, 0, l, h * 0.51, w)
        this.add('cabin', dark, -0.055 * l, 0.72 * h, 0, 0.61 * l, 0.55 * h, w * 0.89)
        this.add('trim', paint, -0.058 * l, 0.99 * h, 0, 0.41 * l, 0.032 * h, w * 0.67)
        this.add('trim', dark, 0, 0.17 * h, 0, l * 0.975, 0.12 * h, 0.95 * w)
        this.add('trim', dark, -0.496 * l, h * 0.245, 0, 0.048, 0.098, w * 0.82)
        this.add('trim', colors.plate, -0.505 * l, h * 0.4, 0, 0.05, 0.138, 0.46)
        this.add('trim', dark, -0.497 * l, h * 0.505, 0, 0.063, 0.075, w * 0.72)
        for (const side of sides) {
            for (const axle of sides)
                this.add(
                    'wheel',
                    tire,
                    axle * l * 0.32,
                    h * 0.207,
                    side * w * 0.46,
                    h * 0.414,
                    w * 0.122,
                    h * 0.414,
                    Math.PI / 2,
                    0,
                    axle > 0 ? e.steering_angle : 0,
                )
            this.add('trim', paint, -0.05 * l, 0.76 * h, side * w * 0.445, 0.095, h * 0.26, 0.025)
            this.add(
                'lamp',
                e.brake_light ? red : colors.tail,
                -0.504 * l,
                0.49 * h,
                side * 0.286 * w,
                0.066,
                0.12,
                0.255 * w,
            )
            this.add(
                'lamp',
                colors.headlight,
                0.498 * l,
                0.47 * h,
                side * 0.28 * w,
                0.066,
                0.13,
                0.25 * w,
            )
            const lit = blink && (side === -1 ? e.left_blinker : e.right_blinker)
            if (lit)
                this.add('lamp', amber, -0.494 * l, 0.49 * h, side * 0.438 * w, 0.08, 0.16, 0.15)
        }
    }
    person(e: EntitySnapshot, time: number) {
        const bike = e.kind === 'Cyclist'
        const h = e.height,
            base = bike ? 0.86 : 0.51 * h,
            shirt = paints[(e.id + 1) % paints.length]
        const stride = Math.sin(time * (bike ? 8 : 6) + e.id) * Math.min(1, e.speed)
        this.add(
            'head',
            bike ? colors.helmet : colors.skin,
            bike ? 0.18 : 0,
            base + 0.39 * h,
            0,
            0.245,
            0.28,
            0.25,
        )
        this.add(
            'limb',
            shirt,
            bike ? 0.08 : 0,
            base + 0.17 * h,
            0,
            0.33,
            0.325,
            0.43,
            0,
            bike ? -0.35 : 0,
        )
        for (const side of sides) {
            this.add(
                'limb',
                dark,
                side * stride * 0.12,
                base * 0.52,
                side * 0.107,
                0.16,
                base * 0.5,
                0.16,
                0,
                side * stride * 0.32,
            )
            this.add(
                'limb',
                shirt,
                bike ? 0.29 : -side * stride * 0.11,
                base + 0.15,
                side * 0.232,
                0.12,
                0.31,
                0.12,
                0,
                bike ? 0.78 : -side * stride * 0.39,
            )
            if (bike) this.add('tire', tire, side * 0.53, 0.34, 0, 0.68, 0.68, 0.68)
        }
        if (bike) {
            this.add('trim', colors.bikeFrame, 0, 0.52, 0, 1.12, 0.09, 0.1)
            this.add('trim', dark, 0.47, 0.74, 0, 0.07, 0.85, 0.07, 0, 0.18)
            this.add('trim', dark, 0.4, 1.13, 0, 0.065, 0.065, 0.56)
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
                this.add('body', colors.cargo, 0, y * 0.5, 0, l, y, w)
                for (const s of sides)
                    this.add('trim', dark, l * 0.28 * s, y * 0.5, 0, l * 0.055, y * 1.01, w * 1.01)
        }
    }
}

export function DynamicActors({ center }: { center: Vector3 }) {
    const actors = useMemo(() => new Actors(), [])
    const [limit, setLimit] = useState(128)
    const requested = useRef(limit)
    const refs = useMemo(
        () => keys.map((key) => (mesh: InstancedMesh | null) => actors.bind(key, mesh)),
        [actors],
    )
    useFrame(() => {
        const mode = useUI.getState().mode
        const sample = mode === 'simulate' || mode === 'drive' ? frameBuffer.sample() : undefined
        for (const m of actors.meshes.values()) m.count = 0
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
        const blink = to.sim_time % 1 < 0.52
        const previous = from.snapshot.entities
        let i = 0
        const root = actors.root
        for (const e of entities) {
            while (i < previous.length && previous[i].id < e.id) i++
            const a = previous[i]?.id === e.id ? previous[i] : e
            const pose = interpolate(a.pose, e.pose, alpha, center, root.position)
            if (e.kind === 'Pedestrian' || e.kind === 'Cyclist') root.position.y += 0.06
            toEuler(pose, root.rotation)
            root.updateMatrix()
            actors.id = e.id
            if (e.kind === 'Pedestrian' || e.kind === 'Cyclist') actors.person(e, to.sim_time)
            else actors.car(e, blink)
            const hit = hasContact(active_contacts, e.id)
            if (
                (hit || selection === e.id || e.kind === 'EgoVehicle') &&
                !(following && e.id === to.ego_entity_id)
            ) {
                const size = 'Circle' in e.footprint ? 0.72 : e.footprint.Rectangle.length * 0.64
                actors.add(
                    'halo',
                    hit ? alert : selection === e.id ? selected : colors.egoRing,
                    0,
                    0.19,
                    0,
                    size,
                    size,
                    1,
                    -Math.PI / 2,
                )
            }
        }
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
    return keys.map((key, i) => (
        <instancedMesh
            key={key}
            name={key}
            ref={refs[i]}
            frustumCulled={false}
            args={[undefined, undefined, limit * capacity[key]]}
            castShadow={key !== 'halo' && key !== 'lamp'}
            onClick={(event) => {
                const id = actors.ids.get(key)?.[event.instanceId ?? -1]
                if (!id || event.delta > 4) return
                event.stopPropagation()
                selectEntity(id)
            }}
        >
            {parts[key]}
            {key === 'lamp' || key === 'halo' ? (
                <meshBasicMaterial side={DoubleSide} toneMapped={false} />
            ) : (
                <meshStandardMaterial
                    roughness={key === 'cabin' ? 0.21 : 0.59}
                    metalness={key === 'body' ? 0.24 : 0.08}
                />
            )}
        </instancedMesh>
    ))
}
