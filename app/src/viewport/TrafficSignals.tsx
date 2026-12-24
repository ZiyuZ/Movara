import { lightState, type Lights } from '@/traffic/signalPreview'
import { poleSites } from './signalSites'
import { initInstanceColors } from './instanceColors'
import { useLayoutEffect, useMemo, useRef, type ReactNode } from 'react'
import { useFrame } from '@react-three/fiber'
import { Color, DoubleSide, InstancedMesh, Object3D, Vector3, type Matrix4 } from 'three'
import { staticFace, type SignFace } from './signFaces'
import type { SignalColor } from '@/generated'
import { useUI } from '@/store/uiStore'
import { useCamera } from '@/store/camera'
import { frameBuffer } from '@/store/frameBuffer'
import { useSignals, pick, phase } from './signals'
import { FaceMaterial } from './signFaces'
import { crossingLamps, walkColor } from './Crossings'
import type { MapProps } from './RoadNetworkMesh'

const colors = {
    Green: new Color(0.014, 1.68, 0.23),
    Red: new Color(2.35, 0.02, 0.006),
    Yellow: new Color(2.6, 1.29, 0.01),
}
const bulbs: SignalColor[] = ['Red', 'Yellow', 'Green']
const off = new Color('#232932')
type Instance = { id?: number; matrix: Matrix4; light?: (snap?: Lights) => Color }
function Batch({
    items,
    name,
    children,
}: {
    items: Instance[]
    name: string
    children: ReactNode
}) {
    const mesh = useRef<InstancedMesh>(null)
    const active = useCamera((s) => s.street)
    useLayoutEffect(() => {
        const m = mesh.current
        if (!m) return
        if (items[0]?.light) initInstanceColors(m)
        items.forEach(({ matrix }, i) => m.setMatrixAt(i, matrix))
        m.instanceMatrix.needsUpdate = true
        m.computeBoundingSphere()
    }, [items])
    useFrame(() => {
        if (!active || !items[0]?.light || !mesh.current) return
        const mode = useUI.getState().mode
        const snap = lightState(
            mode,
            mode === 'drive' || mode === 'simulate' ? frameBuffer.latest()?.snapshot : undefined,
        )
        const m = mesh.current
        for (let i = 0; i < items.length; i++) m.setColorAt(i, items[i].light!(snap))
        if (m.instanceColor) m.instanceColor.needsUpdate = true
    })
    if (!items.length) return null
    return (
        <instancedMesh
            ref={mesh}
            name={name}
            args={[undefined, undefined, items.length]}
            castShadow={!items[0].light}
            onClick={active ? (e) => pick(e, items[e.instanceId ?? -1]?.id) : undefined}
        >
            {children}
        </instancedMesh>
    )
}

type Fixture = ReturnType<typeof useSignals>['fixtures'][number]
function equipment(props: MapProps, fixtures: Fixture[]) {
    const poles: Instance[] = [],
        boxes: Instance[] = [],
        visors: Instance[] = [],
        lenses: Instance[] = [],
        walk: Instance[] = [],
        wait: Instance[] = []
    const signs: { face: SignFace; p: Vector3; rotation: number; id?: number }[] = []
    const root = new Object3D(),
        part = new Object3D()
    let owner: number | undefined
    // Local +Z points upstream, X towards the driver's right.
    function base(p: Vector3, heading: number, id?: number) {
        owner = id
        root.position.copy(p)
        root.rotation.y = heading - Math.PI / 2
        root.updateMatrix()
    }
    function add(
        list: Instance[],
        x: number,
        y: number,
        z: number,
        w: number,
        h: number,
        d: number,
        light?: Instance['light'],
        turn = 0,
    ) {
        part.position.set(x, y, z)
        part.rotation.set(list === visors ? -Math.PI / 2 : 0, 0, turn)
        part.scale.set(w, h, d)
        part.updateMatrix()
        list.push({ id: owner, matrix: root.matrix.clone().multiply(part.matrix), light })
    }
    function pole(h: number, d: number) {
        add(poles, 0, h / 2, 0, d, h, d)
        add(poles, 0, 0.065, 0, d * 2.45, 0.13, d * 2.45)
        add(poles, 0, 0.18, 0, d * 1.52, 0.15, d * 1.52)
    }
    function head(
        f: Fixture,
        x: number,
        h: number,
        k: number,
        lane?: import('@/generated').SignalLane,
    ) {
        add(boxes, x, h, 0.14, 0.48 * k, 1.28 * k, 0.3)
        for (const [i, name] of bulbs.entries()) {
            const y = h + (1 - i) * 0.396 * k
            add(visors, x, y, 0.29 + 0.068 * k, k, k, k)
            add(lenses, x, y, 0.298, 0.16 * k, 0.16 * k, 1, (snap) =>
                phase(f.s, f.id, snap, lane?.left_turn_only, lane?.key) === name
                    ? colors[name]
                    : off,
            )
        }
    }
    const mount = poleSites(props.view, props.center)
    for (const f of fixtures) {
        const { s, p, id } = f
        if (!s.dynamic) {
            const face = staticFace(s)
            if (!face) continue
            const site = mount(p)
            if (!site) continue
            base(site, s.heading, id)
            const height = s.z_offset || 2.36
            pole(height, 0.091)
            signs.push({
                face,
                p: site.clone().setY(site.y + height),
                rotation: root.rotation.y,
                id,
            })
            continue
        }
        const junction = id === undefined ? undefined : props.view.junction_centers[id]
        const a = Math.cos(s.heading),
            b = Math.sin(s.heading)
        const reach = junction
            ? (junction.x - s.position.x) * a + (junction.y - s.position.y) * b
            : 0
        const lanes = (s.approach_lanes ?? []).map(
            ({ position: v }) => (v.x - s.position.x) * b - (v.y - s.position.y) * a,
        )
        const opposing = fixtures.find(
            (o) => o.id === id && o.s.dynamic && Math.cos(o.s.heading - s.heading) < -0.94,
        )
        let site: Vector3 | undefined
        if (reach >= 3 && reach <= 80 && lanes.length >= 2 && s.z_offset <= 4) {
            const span = opposing
                ? (opposing.s.position.x - s.position.x) * a +
                  (opposing.s.position.y - s.position.y) * b
                : 2 * reach
            const far = Math.max(reach, span - 4.9)
            const target = new Vector3(p.x + far * a, opposing?.p.y ?? p.y, p.z - far * b)
            site = mount(target, s.heading)
        }
        if (!site) {
            const near = mount(p)
            if (!near) continue
            base(near, s.heading, id)
            pole(f.height, 0.134)
            head(f, 0, f.height, 1, s.approach_lanes?.[0])
            continue
        }
        // Rebase the suspended heads so they remain above the incoming lane axes.
        const shift = (site.x - p.x) * b + (site.z - p.z) * a
        for (let i = 0; i < lanes.length; i++) lanes[i] -= shift
        base(site, s.heading, id)
        pole(7.05, 0.215)
        const start = Math.min(0, ...lanes) - 0.28,
            end = Math.max(0, ...lanes) + 0.28
        add(poles, (start + end) / 2, 6.93, 0, 0.18, end - start, 0.18, undefined, Math.PI / 2)
        for (const [i, x] of lanes.entries()) {
            add(poles, x, 6.57, 0, 0.084, 0.7, 0.084)
            head(f, x, 6.05, 1.12, s.approach_lanes?.[i])
        }
    }
    for (const l of crossingLamps(props.view, props.center)) {
        const site = mount(l.p)
        if (!site) continue
        base(site, l.heading, l.id)
        pole(2.35, 0.098)
        add(boxes, 0, 2.34, 0.08, 0.43, 0.86, 0.21)
        for (const red of [true, false]) {
            const y = red ? 2.54 : 2.14
            add(red ? wait : walk, 0, y, 0.189, 0.37, 0.37, 1, (snap) =>
                walkColor(l, snap) === (red ? 'Red' : 'Green')
                    ? red
                        ? colors.Red
                        : colors.Green
                    : off,
            )
            add(boxes, 0, y + 0.192, 0.242, 0.423, 0.02, 0.14)
        }
    }
    return { poles, boxes, visors, lenses, signs, wait, walk }
}

export function TrafficSignals(props: MapProps) {
    const { fixtures } = useSignals(props)
    const active = useCamera((s) => s.street)
    const parts = useMemo(() => equipment(props, fixtures), [props.view, props.center, fixtures])
    return (
        <>
            <Batch name="masts" items={parts.poles}>
                <cylinderGeometry args={[0.5, 0.5, 1, 12]} />
                <meshStandardMaterial color="#acb5ba" metalness={0.48} roughness={0.52} />
            </Batch>
            <Batch name="housings" items={parts.boxes}>
                <boxGeometry />
                <meshStandardMaterial color="#1e262e" />
            </Batch>
            <Batch name="visors" items={parts.visors}>
                <cylinderGeometry
                    args={[0.19, 0.19, 0.145, 24, 1, true, -Math.PI * 0.41, Math.PI * 0.82]}
                />
                <meshStandardMaterial color="#111920" side={DoubleSide} />
            </Batch>
            <Batch name="signals" items={parts.lenses}>
                <circleGeometry args={[1, 32]} />
                <meshBasicMaterial toneMapped={false} />
            </Batch>
            {(['wait', 'walk'] as const).map((kind) => (
                <Batch key={kind} name={kind} items={parts[kind]}>
                    <planeGeometry />
                    <FaceMaterial face={{ kind }} />
                </Batch>
            ))}
            {parts.signs.map(({ p, rotation, id, face }, i) => {
                const sides =
                    face.kind === 'stop'
                        ? 8
                        : face.kind === 'yield'
                          ? 3
                          : ['parking', 'pedestrian_crossing'].includes(face.kind)
                            ? 4
                            : 64
                const angle =
                    sides === 3
                        ? Math.PI / 2
                        : sides === 8
                          ? Math.PI / 8
                          : sides === 4
                            ? Math.PI / 4
                            : 0
                const radius = sides === 3 ? 0.66 : 0.51
                return (
                    <group
                        key={i}
                        position={p}
                        rotation-y={rotation}
                        onClick={active ? (e) => pick(e, id) : undefined}
                    >
                        <mesh position-z={0.075} castShadow>
                            <circleGeometry
                                args={[
                                    (radius + 0.01) * (sides === 4 ? Math.SQRT2 : 1),
                                    sides,
                                    angle,
                                ]}
                            />
                            <meshStandardMaterial
                                color="#c7cfd4"
                                metalness={0.32}
                                side={DoubleSide}
                            />
                        </mesh>
                        <mesh position-z={0.082}>
                            <planeGeometry args={[radius * 2, radius * 2]} />
                            <FaceMaterial face={face} />
                        </mesh>
                    </group>
                )
            })}
        </>
    )
}
