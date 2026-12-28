import { motorcycle } from '@/store/actorAssets'
import type { ProjectMap } from '@/lib/orthophoto'
import { AerialLayer } from './AerialLayer'
import { lightState } from '@/traffic/signalPreview'
import { initInstanceColors } from './instanceColors'
import { Crossings } from './Crossings'
import { Guardrails } from './Guardrails'
import { useLayoutEffect, useMemo, useRef, useState } from 'react'
import { extend, useFrame, useThree } from '@react-three/fiber'
import { MeshBasicNodeMaterial } from 'three/webgpu'
import {
    float,
    attribute,
    cameraProjectionMatrix,
    color,
    fwidth,
    mix,
    modelViewMatrix,
    positionGeometry,
    positionWorld,
    smoothstep,
    uniform,
    varying,
    vec3,
    vec4,
} from 'three/tsl'
import { Color, DoubleSide, InstancedMesh, Object3D, Shape, Vector3 } from 'three'
import { toThree } from '@/lib/coords'
import { selectEntity, selectJunction, useCamera } from '@/store/camera'
import { hasContact } from '@/store/frameBuffer'
import { useTheme } from '@/store/theme'
import { useUI } from '@/store/uiStore'
import type { Layers, MapProps } from './RoadNetworkMesh'
import { useSignals, phase } from './signals'
import { interpolate, sampleForRender } from './pose'

const Basic = extend(MeshBasicNodeMaterial)
function paintNodes() {
    const pixels = uniform(1)
    const half = attribute('halfWidth', 'vec2')
    const clip = cameraProjectionMatrix.mul(modelViewMatrix.mul(vec4(positionGeometry, 1)))
    const minimum = clip.w.div(pixels.mul(cameraProjectionMatrix.mul(vec4(0, 1, 0, 0)).y))
    const width = half.length()
    const gain = width.greaterThan(0).select(minimum.div(width.max(0.00001)).clamp(1, 8), float(1))
    const positionNode = positionGeometry.add(vec3(half.x, 0, half.y).mul(gain.sub(1)))
    const colorNode = mix(
        vec3(0.07, 0.1, 0.13),
        attribute('color', 'vec3'),
        varying(gain).inverseSqrt(),
    )
    return { pixels, positionNode, colorNode }
}
function ReferenceGrid({ dark, y }: { dark: boolean; y: number }) {
    const grid = useMemo(() => {
        const line = (spacing: number) => {
            const p = positionWorld.xz.div(spacing)
            const pixel = fwidth(p).max(0.00001)
            const d = p.add(0.5).fract().sub(0.5).abs().div(pixel)
            return smoothstep(0, 1, d.x.min(d.y))
                .oneMinus()
                .mul(smoothstep(0.1, 0.4, pixel.x.max(pixel.y)).oneMinus())
        }
        const base = color(dark ? '#1d262e' : '#edf1f3')
        const minor = mix(base, color(dark ? '#303c45' : '#dde5ea'), line(10))
        return mix(minor, color(dark ? '#3b4852' : '#cbd8df'), line(50))
    }, [dark])
    return (
        <mesh position-y={y} rotation={[-Math.PI / 2, 0, 0]} renderOrder={-4}>
            <planeGeometry args={[12000, 12000]} />
            {/* The grid colors are baked into the compiled node material. */}
            <Basic
                key={dark ? 'dark' : 'light'}
                colorNode={grid}
                depthWrite={false}
                toneMapped={false}
            />
        </mesh>
    )
}

function MapRoads({ layers: [roads, paint] }: Layers) {
    const dark = useTheme((s) => s.theme === 'dark')
    const height = useThree((s) => s.size.height)
    const { pixels, positionNode, colorNode } = useMemo(paintNodes, [])
    pixels.value = Math.max(1, height)
    return (
        <>
            <mesh name="road-bed">
                <bufferGeometry onUpdate={(g) => g.computeBoundingSphere()}>
                    <bufferAttribute attach="attributes-position" args={[roads.positions, 3]} />
                    <bufferAttribute attach="attributes-color" args={[roads.colors, 3]} />
                </bufferGeometry>
                <meshBasicMaterial
                    color={dark ? '#dce6ed' : '#ffffff'}
                    vertexColors
                    side={DoubleSide}
                />
            </mesh>
            <mesh renderOrder={1}>
                <bufferGeometry>
                    <bufferAttribute attach="attributes-position" args={[paint.positions, 3]} />
                    <bufferAttribute attach="attributes-color" args={[paint.colors, 3]} />
                    <bufferAttribute attach="attributes-halfWidth" args={[paint.widths, 2]} />
                </bufferGeometry>
                <Basic
                    positionNode={positionNode}
                    colorNode={colorNode}
                    toneMapped={false}
                    side={DoubleSide}
                    polygonOffset
                    polygonOffsetFactor={-2}
                    polygonOffsetUnits={-3}
                />
            </mesh>
        </>
    )
}
const car = new Shape()
car.moveTo(-0.5, -0.5)
car.lineTo(0.3, -0.5)
car.lineTo(0.5, -0.26)
car.lineTo(0.5, 0.26)
car.lineTo(0.3, 0.5)
car.lineTo(-0.5, 0.5)
car.closePath()
const arrow = new Shape()
arrow.moveTo(-0.38, -0.46)
arrow.lineTo(0.5, 0)
arrow.lineTo(-0.38, 0.46)
arrow.lineTo(-0.09, 0)
arrow.closePath()
// Direction glyphs in the local approach frame (+X is forward).
const capsule = new Shape()
capsule.absarc(0.22, 0, 0.5, -Math.PI / 2, Math.PI / 2, false)
capsule.absarc(-0.22, 0, 0.5, Math.PI / 2, (3 * Math.PI) / 2, false)
capsule.closePath()
const straight = new Shape()
straight.moveTo(-0.48, -0.11)
straight.lineTo(0.02, -0.11)
straight.lineTo(0.02, -0.33)
straight.lineTo(0.53, 0)
straight.lineTo(0.02, 0.33)
straight.lineTo(0.02, 0.11)
straight.lineTo(-0.48, 0.11)
straight.closePath()
const turn = new Shape()
turn.moveTo(-0.47, -0.36)
turn.lineTo(-0.47, -0.15)
turn.lineTo(-0.07, -0.15)
turn.quadraticCurveTo(0.11, -0.15, 0.11, 0.07)
turn.lineTo(-0.12, 0.07)
turn.lineTo(0.2, 0.47)
turn.lineTo(0.53, 0.07)
turn.lineTo(0.32, 0.07)
turn.quadraticCurveTo(0.32, -0.36, -0.07, -0.36)
turn.closePath()
const symbols = {
    housing: <shapeGeometry args={[capsule]} />,
    through: <shapeGeometry args={[straight]} />,
    turn: <shapeGeometry args={[turn]} />,
    center: <ringGeometry args={[0.28, 0.46, 18]} />,
    rim: <circleGeometry args={[0.5, 16]} />,
    dot: <circleGeometry args={[0.5, 16]} />,
    outline: <shapeGeometry args={[car]} />,
    vehicle: <shapeGeometry args={[car]} />,
    heading: <shapeGeometry args={[arrow]} />,
    riderRim: <shapeGeometry args={[arrow]} />,
    rider: <shapeGeometry args={[arrow]} />,
    hazard: <circleGeometry args={[0.65, 3, Math.PI / 2]} />,
    halo: <ringGeometry args={[0.43, 0.5, 40]} />,
}
type SymbolName = keyof typeof symbols
const names = Object.keys(symbols) as SymbolName[]
const palette = {
    dark: {
        center: new Color('#9cadbc'),
        vehicle: new Color('#bbd4e8'),
        ego: new Color('#16dfbb'),
        bike: new Color('#b794ff'),
        pedestrian: new Color('#ffce79'),
        selected: new Color('#55ffe0'),
    },
    light: {
        center: new Color('#d1e1e8'),
        vehicle: new Color('#99c9ff'),
        ego: new Color('#00e5bd'),
        bike: new Color('#d1afff'),
        pedestrian: new Color('#ffcb66'),
        selected: new Color('#00ffe1'),
    },
}
const light = {
    Red: new Color('#ff5953'),
    Green: new Color('#45ecac'),
    Yellow: new Color('#ffcb43'),
}
const electric = new Color('#27bbb1')
const moto = new Color('#dc6854')
const delivery = new Color('#ff974e')
const shared = new Color('#51d3ec')
const dark = new Color('#111d28'),
    inactive = new Color('#82919e'),
    collision = new Color('#ff4e49'),
    warning = new Color('#ff803a'),
    white = new Color('#ecfffc')
function MapSymbols({ view, center, amount }: MapProps & { amount: React.RefObject<number> }) {
    const colors = palette[useTheme((s) => s.theme)]
    const { fixtures, points } = useSignals({ view, center })
    const groups = useMemo(
        () =>
            fixtures
                .filter((f) => f.s.dynamic)
                .map(({ s, id, p }) => {
                    const lanes = s.approach_lanes ?? []
                    const anchor = p.clone()
                    if (lanes.length) {
                        anchor.setScalar(0)
                        for (const l of lanes) anchor.add(toThree(l.position))
                        anchor.divideScalar(lanes.length).sub(center)
                    }
                    const left = lanes.some((l) => l.left_turn_only)
                    function offset(leftOnly: boolean) {
                        const selected = lanes.filter((l) => l.left_turn_only === leftOnly)
                        return (
                            selected.reduce((sum, l) => {
                                const dx = l.position.x - center.x - anchor.x
                                const dy = l.position.y + center.z + anchor.z
                                return sum + dy * Math.cos(s.heading) - dx * Math.sin(s.heading)
                            }, 0) / Math.max(1, selected.length)
                        )
                    }
                    return {
                        s,
                        id,
                        anchor,
                        left,
                        heads: lanes.map((l) => ({ lane: l, p: toThree(l.position).sub(center) })),
                        leftOffset: offset(true),
                        rightOffset: offset(false),
                        through: !left || lanes.some((l) => !l.left_turn_only),
                    }
                }),
        [fixtures, center],
    )
    const [capacity, resize] = useState(128)
    const requested = useRef(capacity)
    const pool = useMemo(() => {
        const meshes = new Map<SymbolName, InstancedMesh>()
        const ids = new Map<SymbolName, (number | undefined)[]>()
        const refs = names.map((key) => (mesh: InstancedMesh | null) => {
            if (!mesh) {
                meshes.delete(key)
                return
            }
            initInstanceColors(mesh)
            mesh.count = 0
            meshes.set(key, mesh)
            ids.set(key, [])
        })
        const obj = new Object3D(),
            position = new Vector3()
        const put = (
            part: SymbolName,
            color: Color,
            p: Vector3,
            w: number,
            h = w,
            yaw = 0,
            owner?: number,
        ) => {
            const mesh = meshes.get(part)
            if (!mesh || mesh.count >= mesh.instanceMatrix.count) return
            obj.position.copy(p)
            obj.rotation.set(-Math.PI / 2, yaw, 0, 'YXZ')
            obj.scale.set(w, h, 1)
            obj.updateMatrix()
            const index = mesh.count++
            mesh.setMatrixAt(index, obj.matrix)
            mesh.setColorAt(index, color)
            const list = ids.get(part)
            if (list) list[index] = owner
        }
        return { meshes, ids, refs, position, put }
    }, [])
    useFrame(({ camera, size }) => {
        if (amount.current >= 1) return
        const { meshes, position, put } = pool
        for (const mesh of meshes.values()) mesh.count = 0
        const scale = 2 / Math.max(1, size.height) / camera.projectionMatrix.elements[5]
        const metres = scale * ('isOrthographicCamera' in camera ? 1 : Math.max(1, camera.position.y))
        // At district scale, 13 screen pixels can be wider than an entire
        // crossing. Keep the approach lamps on their own sides of the box.
        const px = metres <= 0.7 ? metres : 0.7 + 0.37 * Math.log1p((metres - 0.7) / 0.37)
        const mode = useUI.getState().mode
        const sample = mode === 'simulate' || mode === 'drive' ? sampleForRender() : undefined
        const snap = sample?.to.snapshot
        const lamps = lightState(mode, snap)
        const total =
            points.length +
            groups.reduce((n, g) => n + Math.max(2, g.heads.length), 0) +
            (snap?.entities.length ?? 0) +
            (snap?.hazards.length ?? 0)
        if (total > requested.current) {
            requested.current = 2 ** Math.ceil(Math.log2(total))
            resize(requested.current)
        }
        for (const { p, id } of points)
            put('center', colors.center, p, Math.max(0.65, 6 * px), undefined, 0, id)
        for (const { s, id, anchor, left, leftOffset, rightOffset, through, heads } of groups) {
            const owner = id === undefined ? undefined : -1 - id
            const size = Math.max(1.12, px * 13)
            if (
                heads.length &&
                lamps?.junction_signals.some(
                    (j) =>
                        j.junction_id === id && j.timing.stages.some((st) => st.held_lanes.length),
                )
            ) {
                const width = Math.min(2.55, size)
                for (const { lane, p } of heads) {
                    const color = phase(s, id, lamps, lane.left_turn_only, lane.key)
                    put('housing', dark, p, width, width, s.heading, owner)
                    put(
                        lane.left_turn_only ? 'turn' : 'through',
                        color ? light[color] : inactive,
                        p,
                        width * 0.96,
                        width * 0.96,
                        s.heading,
                        owner,
                    )
                }
                continue
            }
            const paired =
                left &&
                through &&
                lamps?.junction_signals.some(
                    (j) =>
                        j.junction_id === id &&
                        (j.phasing_scheme === 'ProtectedLeft' || j.phasing_scheme === 'Custom'),
                )
            const side = paired ? size * 0.54 : 0
            const yaw = s.heading
            const along = 0.22 * size
            for (let i = 0; i < (paired ? 2 : 1); i++) {
                const offset = !paired
                    ? 0
                    : i === 0
                      ? Math.max(side, leftOffset)
                      : Math.min(-side, rightOffset)
                const isLeft = left && (!through || (!!paired && i === 0))
                position.copy(anchor)
                position.x += along * Math.cos(yaw) - offset * Math.sin(yaw)
                position.z -= along * Math.sin(yaw) + offset * Math.cos(yaw)
                const color = phase(s, id, lamps, isLeft)
                put('housing', dark, position, size, size, yaw, owner)
                put(
                    isLeft ? 'turn' : 'through',
                    color ? light[color] : inactive,
                    position,
                    size * 0.96,
                    size * 0.96,
                    yaw,
                    owner,
                )
            }
        }
        if (sample && snap) {
            const prev = sample.from.snapshot.entities
            let j = 0
            const selected = useUI.getState().entityId
            for (const e of snap.entities) {
                while (j < prev.length && prev[j].id < e.id) j++
                const { yaw } = interpolate(
                    prev[j]?.id === e.id ? prev[j] : e,
                    e,
                    sample,
                    center,
                    position,
                )
                const owner = e.id
                let l: number
                if (e.kind === 'Cyclist' || motorcycle(e.vehicle_body)) {
                    // Keep a notched direction marker even at overview scale.
                    let tint = colors.bike
                    if (e.kind === 'EgoVehicle') tint = colors.ego
                    else if (e.vehicle_body === 'Motorcycle') tint = moto
                    else if (e.vehicle_body === 'ElectricMotorcycle' || e.rider?.kind === 'ElectricBike')
                        tint = electric
                    else if (e.rider?.kind === 'DeliveryBike') tint = delivery
                    else if (e.rider?.kind === 'SharedBike') tint = shared
                    l = Math.max(1.85, 10 * px)
                    const w = Math.max(1.06, 8 * px)
                    put('riderRim', dark, position, l + 2.6 * px, w + 2.6 * px, yaw, owner)
                    put('rider', tint, position, l, w, yaw, owner)
                } else if (e.kind !== 'Pedestrian' && 'Rectangle' in e.footprint) {
                    const ego = e.kind === 'EgoVehicle'
                    l = Math.max(e.footprint.Rectangle.length, ego ? 13 * metres : 8 * px)
                    const w = Math.max(e.footprint.Rectangle.width, l * 0.45)
                    put(
                        'outline',
                        ego ? white : dark,
                        position,
                        l + 1.7 * px,
                        w + 1.7 * px,
                        yaw,
                        owner,
                    )
                    put('vehicle', ego ? colors.ego : colors.vehicle, position, l, w, yaw, owner)
                    put('heading', dark, position, l * 0.63, w * 0.78, yaw, owner)
                } else {
                    l = Math.max(0.62, 4 * px)
                    put('rim', dark, position, l + 1.8 * px, undefined, 0, owner)
                    put('dot', colors.pedestrian, position, l, undefined, 0, owner)
                }
                const hit = hasContact(snap.active_contacts, e.id)
                if (hit || selected === e.id)
                    put(
                        'halo',
                        hit ? collision : colors.selected,
                        position,
                        Math.max(l + 6 * px, 13 * metres),
                        undefined,
                        0,
                        owner,
                    )
            }
            for (const h of snap.hazards) {
                toThree(h.pose.position, position).sub(center)
                put('hazard', warning, position, Math.max(11 * px, h.width), undefined, 0, h.id)
                if (hasContact(snap.active_contacts, h.id))
                    put(
                        'halo',
                        collision,
                        position,
                        Math.max(16 * px, h.width * 1.4),
                        undefined,
                        0,
                        h.id,
                    )
            }
        }
        for (const m of meshes.values()) {
            m.instanceMatrix.needsUpdate = true
            if (m.instanceColor) m.instanceColor.needsUpdate = true
            m.boundingSphere = null
        }
    })
    return names.map((name, i) => (
        <instancedMesh
            key={name}
            ref={pool.refs[i]}
            name={'map-' + name}
            frustumCulled={false}
            args={[undefined, undefined, capacity]}
            renderOrder={10 + i}
            onClick={(e) => {
                const owner = pool.ids.get(name)?.[e.instanceId ?? -1]
                if (useCamera.getState().street || owner === undefined || e.delta > 4) return
                e.stopPropagation()
                if (name === 'center') selectJunction(owner, e.nativeEvent.detail)
                else if (owner < 0) selectJunction(-owner - 1, e.nativeEvent.detail)
                else selectEntity(owner, e.nativeEvent.detail)
            }}
        >
            {symbols[name]}
            <meshBasicMaterial transparent depthTest={false} depthWrite={false} side={DoubleSide} />
        </instancedMesh>
    ))
}

export function Map2DLayer({
    view,
    center,
    layers,
    active,
    amount,
    aerial,
}: MapProps & Layers & { active: boolean; amount: React.RefObject<number>; aerial?: ProjectMap }) {
    const dark = useTheme((s) => s.theme === 'dark')
    const scene = useThree((s) => s.scene)
    useLayoutEffect(() => {
        if (!active) return
        scene.background = new Color(dark ? '#1d262e' : '#edf1f3')
        return () => {
            scene.background = null
        }
    }, [active, dark, scene])
    return (
        <>
            <scene visible={active} name="map">
                <color attach="background" args={[dark ? '#1d262e' : '#edf1f3']} />
                <Guardrails view={view} center={center} flat />
                <ReferenceGrid dark={dark} y={view.bounds_min.z - center.y - 1} />
                {aerial && (
                    <AerialLayer active={active} map={aerial} center={center} y={view.bounds_min.z - center.y - 0.75} />
                )}
                <MapRoads layers={layers} />
                <MapSymbols view={view} center={center} amount={amount} />
                <Crossings view={view} center={center} street={false} />
            </scene>
        </>
    )
}
