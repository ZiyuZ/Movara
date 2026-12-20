import { useMemo, useRef, useState } from 'react'
import { useFrame, useThree } from '@react-three/fiber'
import { Grid } from '@react-three/drei/core/Grid.js'
import { Color, DoubleSide, InstancedMesh, Object3D, Shape, Vector3 } from 'three'
import { toThree } from '@/lib/coords'
import { selectEntity, selectJunction, useCamera } from '@/store/camera'
import { frameBuffer, hasContact } from '@/store/frameBuffer'
import { useTheme } from '@/store/theme'
import { useUI } from '@/store/uiStore'
import type { Layers, MapProps } from './RoadNetworkMesh'
import { useSignals, phase } from './signals'
import { interpolate } from './pose'

const paintVertex = `
attribute vec2 halfWidth;
uniform float pixels;
varying vec3 ink;
void main(){
    vec4 p=projectionMatrix*modelViewMatrix*vec4(position,1.);
    float w=length(halfWidth);
    float minimum=p.w/(pixels*projectionMatrix[1][1]);
    float gain=w>0.?clamp(minimum/w,1.,8.):1.;
    vec3 v=position+vec3(halfWidth.x,0.,halfWidth.y)*(gain-1.);
    gl_Position=projectionMatrix*modelViewMatrix*vec4(v,1.);
    ink=mix(vec3(.07,.1,.13),color,inversesqrt(gain));
}`
const paintFragment = `
varying vec3 ink;
void main(){
    gl_FragColor=vec4(ink,1.);
    #include <colorspace_fragment>
}`

function MapRoads({ layers: [roads, paint] }: Layers) {
    const dark = useTheme((s) => s.theme === 'dark')
    const height = useThree((s) => s.size.height)
    const uniforms = useMemo(() => ({ pixels: { value: height } }), [height])
    return (
        <>
            <mesh name="road-bed">
                <bufferGeometry onUpdate={g=>g.computeBoundingSphere()}>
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
                <shaderMaterial
                    vertexColors
                    uniforms={uniforms}
                    vertexShader={paintVertex}
                    fragmentShader={paintFragment}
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
const dark = new Color('#111d28'),
    inactive = new Color('#82919e'),
    collision = new Color('#ff4e49'),
    warning = new Color('#ff803a'),
    white = new Color('#ecfffc')
function MapSymbols({ view, center }: MapProps) {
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
        if (useCamera.getState().street) return
        const { meshes, position, put } = pool
        for (const mesh of meshes.values()) mesh.count = 0
        const scale = 2 / Math.max(1, size.height) / camera.projectionMatrix.elements[5]
        const px = scale * ('isOrthographicCamera' in camera ? 1 : Math.max(1, camera.position.y))
        const mode = useUI.getState().mode
        const sample = mode === 'simulate' || mode === 'drive' ? frameBuffer.sample() : undefined
        const snap = sample?.to.snapshot
        const total =
            points.length +
            groups.length * 2 +
            (snap?.entities.length ?? 0) +
            (snap?.hazards.length ?? 0)
        if (total > requested.current) {
            requested.current = 2 ** Math.ceil(Math.log2(total))
            resize(requested.current)
        }
        for (const { p, id } of points)
            put('center', colors.center, p, Math.max(0.65, 6 * px), undefined, 0, id)
        for (const { s, id, anchor, left, leftOffset, rightOffset, through } of groups) {
            const owner = id === undefined ? undefined : -1 - id
            const size = Math.max(1.12, px * 13)
            const paired =
                left &&
                through &&
                snap?.junction_signals.some(
                    (j) => j.junction_id === id && j.phasing_scheme === 'ProtectedLeft',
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
                const color = phase(s, id, snap, isLeft)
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
                    prev[j]?.id === e.id ? prev[j].pose : e.pose,
                    e.pose,
                    sample.alpha,
                    center,
                    position,
                )
                const owner = e.id
                const bicycle = e.kind === 'Cyclist'
                const ego = e.kind === 'EgoVehicle'
                const car = e.kind === 'BackgroundVehicle' || ego
                const l =
                    car && 'Rectangle' in e.footprint
                        ? Math.max(e.footprint.Rectangle.length, (ego ? 13 : 8) * px)
                        : Math.max(0.62, (bicycle ? 5 : 4) * px)
                const w =
                    car && 'Rectangle' in e.footprint
                        ? Math.max(e.footprint.Rectangle.width, l * 0.45)
                        : l
                if (car) {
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
                    put('rim', dark, position, l + 1.8 * px, undefined, 0, owner)
                    put(
                        'dot',
                        bicycle ? colors.bike : colors.pedestrian,
                        position,
                        l,
                        undefined,
                        0,
                        owner,
                    )
                }
                const hit = hasContact(snap.active_contacts, e.id)
                if (hit || selected === e.id)
                    put(
                        'halo',
                        hit ? collision : colors.selected,
                        position,
                        l + 6 * px,
                        undefined,
                        0,
                        owner,
                    )
            }
            for (const h of snap.hazards) {
                toThree(h.pose.position, position).sub(center)
                put('hazard', warning, position, Math.max(11 * px, h.width))
                if (hasContact(snap.active_contacts, h.id))
                    put('halo', collision, position, Math.max(16 * px, h.width * 1.4))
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
                if (name === 'center') selectJunction(owner)
                else if (owner < 0) selectJunction(-owner - 1)
                else selectEntity(owner)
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
}: MapProps & Layers & { active: boolean }) {
    const dark = useTheme((s) => s.theme === 'dark')
    return (
        <>
            {active && <color attach="background" args={[dark ? '#1d262e' : '#edf1f3']} />}
            <group visible={active} name="map">
                <Grid
                    position-y={view.bounds_min.z - center.y - 1}
                    args={[12000, 12000]}
                    cellSize={10}
                    sectionSize={50}
                    cellThickness={0.55}
                    sectionThickness={0.85}
                    cellColor={dark ? '#27313a' : '#e4eaee'}
                    sectionColor={dark ? '#303c45' : '#d5dfe4'}
                    fadeDistance={9000}
                />
                <MapRoads layers={layers} />
                <MapSymbols view={view} center={center} />
            </group>
        </>
    )
}
