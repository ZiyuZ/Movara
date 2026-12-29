import { lampSeconds, digitMask } from './signalCountdown'
import { lightState, type Lights } from '@/traffic/signalPreview'
import { cycleHeads, mastSite, poleSites, type SignalStyle } from './signalSites'
import { signMount, signProfile, signPrint, signTray } from './streetSigns'
import type { BufferGeometry } from 'three'
import { initInstanceColors } from './instanceColors'
import { useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { useFrame } from '@react-three/fiber'
import { Color, DoubleSide, InstancedMesh, Object3D, Shape, Vector3, type Matrix4 } from 'three'
import { staticFace, type SignFace } from './signFaces'
import type { SignalColor, SignalGroup } from '@/generated'
import { useUI } from '@/store/uiStore'
import { useCamera } from '@/store/camera'
import { frameBuffer } from '@/store/frameBuffer'
import { useSignals, pick, phase } from './signals'
import { FaceMaterial } from './signFaces'
import { crossingLamps, walkColor } from './Crossings'
import { toThree } from '@/lib/coords'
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
    geometry,
}: {
    geometry?: BufferGeometry
    items: Instance[]
    name: string
    children: ReactNode
}) {
    const mesh = useRef<InstancedMesh>(null)
    const active = useCamera((s) => s.street)
    const batch = useMemo(() => ({
        eye: new Vector3(Infinity, 0, 0),
        probe: new Vector3(),
        visible: items.slice(),
        lights: null as Lights | undefined | null,
    }), [items])
    useLayoutEffect(() => {
        const m = mesh.current
        if (!m) return
        batch.eye.x = Infinity
        batch.lights = null
        batch.visible = items.slice()
        m.count = items.length
        if (items[0]?.light) initInstanceColors(m)
        m.instanceMatrix.clearUpdateRanges()
        items.forEach(({ matrix }, i) => m.setMatrixAt(i, matrix))
        m.instanceMatrix.needsUpdate = true
        m.computeBoundingSphere()
    }, [items, batch])
    useFrame(({camera}) => {
        const m = mesh.current
        if (!m || !active) return
        // A metropolitan map can have thousands of LED segments. Compact
        // visible instances together, retaining the matching junction IDs
        // for picking as well as the live colour callbacks.
        if (items.length > 128 && batch.eye.distanceToSquared(camera.position) > 144) {
            const range = name === 'countdowns' || name === 'visors' || name === 'rims' ? 240 : 540
            batch.eye.copy(camera.position)
            batch.visible.length = 0
            m.count = 0
            for (const entry of items) {
                if (batch.probe.setFromMatrixPosition(entry.matrix).distanceToSquared(batch.eye) > range ** 2)
                    continue
                m.setMatrixAt(m.count++, entry.matrix)
                batch.visible.push(entry)
            }
            m.instanceMatrix.clearUpdateRanges()
            m.instanceMatrix.addUpdateRange(0, m.count * 16)
            m.instanceMatrix.needsUpdate = true
            batch.lights = null
        }
        if (!items[0]?.light || !m.count) return
        const mode = useUI.getState().mode
        const snap = lightState(
            mode,
            mode === 'drive' || mode === 'simulate' ? frameBuffer.latest()?.snapshot : undefined,
        )
        if (snap === batch.lights) return
        batch.lights = snap
        for (let i = 0; i < m.count; i++) m.setColorAt(i, batch.visible[i].light!(snap))
        if (m.instanceColor) {
            m.instanceColor.clearUpdateRanges()
            m.instanceColor.addUpdateRange(0, m.count * 3)
            m.instanceColor.needsUpdate = true
        }
    })
    if (!items.length) return null
    return (
        <instancedMesh
            ref={mesh}
            name={name}
            args={[geometry, undefined, items.length]}
            castShadow={!items[0].light}
            onClick={active ? (e) => pick(e, batch.visible[e.instanceId ?? -1]?.id) : undefined}
        >
            {children}
        </instancedMesh>
    )
}

type Fixture = ReturnType<typeof useSignals>['fixtures'][number]
const arrow = new Shape()
arrow.moveTo(-1, 0)
for (const [x, y] of [[-0.14, 0.84], [-0.14, 0.28], [0.9, 0.28], [0.9, -0.28], [-0.14, -0.28], [-0.14, -0.84]])
    arrow.lineTo(x, y)
arrow.closePath()

function equipment(props: MapProps, fixtures: Fixture[], overrides: Map<number, boolean>, style?: SignalStyle, detailed = true) {
    const equipped = (id?: number) => (id != null ? overrides.get(id) : undefined) ?? style?.countdowns
    const poles: Instance[] = [],
        boxes: Instance[] = [],
        visors: Instance[] = [],
        lenses: Instance[] = [],
        turns: Instance[] = [],
        panels: Instance[] = [],
        leds: Instance[] = [],
        rims: Instance[] = [],
        cycle: Instance[] = [],
        walk: Instance[] = [],
        wait: Instance[] = []
    const signs = new Map<string, { face: SignFace; items: Instance[] }>()
    const trays = new Map<number, Instance[]>()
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
    function counter(
        id: number,
        group: SignalGroup,
        left: boolean,
        x: number,
        y: number,
        z: number,
        scale: number,
        color: (snap?: Lights) => SignalColor | undefined,
    ) {
        add(boxes, x, y, z, 1.26 * scale, 0.97 * scale, 0.19)
        add(boxes, x, y + 0.5 * scale, z + 0.09, 1.31 * scale, 0.045, 0.36)
        // Compute one reading per display per simulation snapshot, including replay.
        let previous: Lights | undefined
        let mask = 0
        let lit = off
        for (let digit = 0; digit < 2; digit++) {
            const cx = x + (digit ? -0.29 : 0.29) * scale
            const positions = [[0, 1], [1, 0.5], [1, -0.5], [0, -1], [-1, -0.5], [-1, 0.5], [0, 0]]
            for (const [index, [a, b]] of positions.entries()) {
                const bit = 1 << (index + digit * 7)
                const light = (snap?: Lights) => {
                    if (snap !== previous) {
                        previous = snap
                        const j = snap?.junction_signals.find((j) => j.junction_id === id)
                        const c = color(snap)
                        lit = c ? colors[c] : off
                        const strategy = snap?.signal_controller?.strategy
                        const scheduled = !strategy || strategy === 'FixedTime' || strategy === 'GreenWave'
                        mask = scheduled && j && c ? digitMask(lampSeconds(j, group, left, c)) : 0
                    }
                    return mask & bit ? lit : off
                }
                add(leds, cx + a * 0.196 * scale, y + b * 0.362 * scale, z + 0.099,
                    (a ? 0.086 : 0.355) * scale, (a ? 0.318 : 0.086) * scale, 1, light)
            }
        }
    }
    function head(
        f: Fixture,
        x: number,
        h: number,
        k: number,
        lane?: import('@/generated').SignalLane,
    ) {
        const local = style?.country === 'CN' || equipped(f.id)
        if (local && detailed) {
            add(panels, x, h, 0.01, 0.60 * k, 1.42 * k, 0.06)
            add(boxes, x, h, 0.05, 0.56 * k, 1.38 * k, 0.06)
        }
        add(boxes, x, h, 0.14, 0.48 * k, 1.28 * k, 0.3)
        for (const [i, name] of bulbs.entries()) {
            const y = h + (1 - i) * 0.396 * k
            add(visors, x, y, 0.29 + 0.068 * k, k, k, k)
            const turn = lane?.left_turn_only
            if (local && detailed) add(rims, x, y, 0.294, 0.19 * k, 0.19 * k, 1)
            const size = (turn ? 0.18 : local ? 0.172 : 0.16) * k
            add(turn ? turns : lenses, x, y, 0.298, size, size, 1, (snap) =>
                phase(f.s, f.id, snap, lane?.left_turn_only, lane?.key) === name
                    ? colors[name]
                    : off,
            )
        }
    }
    // A compiled site is also a physical obstacle. Do not shift it a
    // second time in the renderer. Keep local placement for old views.
    const posts = props.view.street_posts
    const mount: ReturnType<typeof poleSites> = posts
        ? () => undefined
        : poleSites(props.view, props.center)
    for (const f of fixtures) {
        const { s, p, id } = f
        const local = equipped(id)
        const post = posts?.roadside[f.index]
        if (!s.dynamic) {
            const face = staticFace(s)
            if (!face) continue
            const site = post ? toThree(post).sub(props.center) : mount(p, { placement: 'sign' })
            if (!site) continue
            base(site, s.heading, id)
            const height = s.z_offset || 2.36
            const { sides, diameter, backing, key } = signProfile(face)
            const plate = trays.get(sides) ?? []
            trays.set(sides, plate)
            const artwork = signs.get(key) ?? { face, items: [] }
            signs.set(key, artwork)
            pole(height + 0.2, signMount.postDiameter)
            for (const dy of [-0.15, 0.15]) {
                add(panels, 0, height + dy, signMount.bracketCenter, 0.44, 0.054, signMount.bracketDepth)
            }
            add(plate, 0, height, signMount.trayCenter, backing, backing, 1)
            add(artwork.items, 0, height, signMount.print, diameter, diameter, 1)
            continue
        }
        const junction = id === undefined ? undefined : props.view.junction_centers[id]
        const a = Math.cos(s.heading),
            b = Math.sin(s.heading)
        const offsets = (s.approach_lanes ?? []).map(
            ({ position: v }) => (v.x - s.position.x) * b - (v.y - s.position.y) * a,
        )
        const support = !posts || s.mast ? mastSite(f, junction, fixtures, mount, style) : undefined
        if (!support) {
            const near = post ? toThree(post).sub(props.center) : mount(p)
            if (!near) continue
            base(near, s.heading, id)
            pole(f.height, 0.134)
            const lane = s.approach_lanes?.[0]
            head(f, 0, f.height, 1, lane)
            if (local && id != null && s.signal_group) {
                counter(id, s.signal_group, !!lane?.left_turn_only, 0, f.height - 1.06, 0.16, 0.56,
                    (snap) => phase(s, id, snap, lane?.left_turn_only, lane?.key))
            }
            continue
        }
        const beams = [support]
        if (support.repeater) beams.push({ site: support.repeater, suspension: 0 })
        for (const { site, suspension } of beams) {
            const height = s.mast?.head_height ?? 6.32
            const beam = height + 0.88
            // Both beams project the same lane centres onto their own support.
            const shift = (site.x - p.x) * b + (site.z - p.z) * a
            const lanes = offsets.map((offset) => offset - shift)
            base(site, s.heading, id)
            const xs = suspension ? lanes : [0, ...lanes]
            const start = Math.min(...xs) - 0.28,
                end = Math.max(...xs) + (suspension ? 1.87 : 0.28)
            if (!suspension) pole(beam + 0.12, 0.215)
            else {
                for (const x of [start + 0.5, (start + end) / 2, end - 0.5]) {
                    add(poles, x, (suspension + beam) / 2, 0, 0.195, suspension - beam, 0.195)
                    add(boxes, x, suspension - 0.07, 0, 0.54, 0.18, 0.47)
                }
            }
            add(poles, (start + end) / 2, beam, 0, 0.18, end - start, 0.18, undefined, Math.PI / 2)
            if (local && id != null && s.signal_group) {
                if (detailed) {
                    add(poles, (start + end) / 2, beam + 0.43, 0, 0.09, end - start, 0.09, undefined, Math.PI / 2)
                    if (!suspension) add(poles, 0, beam + 0.30, 0, 0.19, 0.54, 0.19)
                    for (let x = start + 0.5; x < end; x += 1.5)
                        add(poles, x, beam + 0.21, 0, 0.055, 0.66, 0.055, undefined, Math.PI / 4)
                }
                for (const left of [true, false]) {
                    const i = s.approach_lanes?.findIndex((lane) => lane.left_turn_only === left) ?? -1
                    if (i < 0) continue
                    const lane = s.approach_lanes![i]
                    const x = lanes[i] + 1.22
                    add(poles, x, beam - 0.32, 0, 0.08, 0.7, 0.08)
                    counter(id, s.signal_group, left, x, height, 0.14, 1.08,
                        (snap) => phase(s, id, snap, left, lane.key))
                }
            }
            for (const [i, x] of lanes.entries()) {
                add(poles, x, beam - 0.36, 0, 0.084, 0.7, 0.084)
                head(f, x, height, 1.12, s.approach_lanes?.[i])
            }
        }
    }
    if (posts || (style?.countdowns && style.country === 'CN')) {
        const cycleLane=cycleHeads(props.view)
        for (const { s, id, p, index } of fixtures) {
            const lane=cycleLane(s)
            if (!lane || id==null || !s.signal_group)continue
            const post = posts?.cycle[index]
            const site = post
                ? toThree(post).sub(props.center)
                : mount(new Vector3(p.x+6.4*Math.cos(s.heading),p.y,p.z-6.4*Math.sin(s.heading)), { placement: 'curb' })
                    ?? mount(p, { placement: 'curb' })
            if(!site)continue
            base(site,s.heading,id)
            pole(3.48,.116)
            add(boxes,0,3.24,.096,.49,1.38,.19)
            const reading=(snap?:Lights)=>phase(s,id,snap,false,lane)
            for(const [i,name] of bulbs.entries()){
                const y=3.24+(1-i)*.417
                add(cycle,0,y,.199,.397,.397,1,(snap)=>reading(snap)===name?colors[name]:off)
                add(boxes,0,y+.199,.253,.48,.017,.17)
            }
            if (equipped(id)) counter(id,s.signal_group,false,0,2.245,.109,.485,reading)
        }
    }
    for (const l of crossingLamps(props.view, props.center)) {
        const site = posts ? l.p : mount(l.p)
        if (!site) continue
        base(site, l.heading, l.id)
        if (equipped(l.id) && l.group) {
            const at = props.view.junction_centers[l.id]
            const tower = detailed && at && Array.isArray(style?.towers) && style.towers.some(([x,y]) => Math.hypot(at.x-x,at.y-y) < 10)
            if (tower) {
                add(panels, 0, 1.54, -0.04, 0.64, 3.08, 0.38)
                add(boxes, 0, 1.54, 0.092, 0.56, 3, 0.16)
                for (const side of [-1, 1])
                    add(leds, side * 0.29, 1.56, 0.184, 0.041, 2.88, 1, (snap) =>
                        { const c=walkColor(l, snap); return c ? colors[c] : off })
                add(rims, 0, 2.89, 0.192, 0.064, 0.064, 1)
            } else pole(2.45, 0.098)
            counter(l.id, l.group, false, 0, 1.75, 0.137, 0.43, (snap) => walkColor(l, snap))
        } else pole(2.45, 0.098)
        add(boxes, 0, 2.44, 0.08, 0.43, 0.86, 0.21)
        for (const red of [true, false]) {
            const y = red ? 2.64 : 2.24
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
    return { poles, boxes, visors, lenses, trays, signs, wait, walk, cycle, leds, turns, panels, rims }
}

export function TrafficSignals(props: MapProps & { style?: SignalStyle; detailed: boolean }) {
    const { fixtures } = useSignals(props)
    // Rebuild the hardware only when an actual fixture changes. Ticking
    // digits and signal colours continue to update in the instance buffer.
    const [overrides, setOverrides] = useState(() => new Map<number, boolean>())
    const previous = useRef<Lights | null | undefined>(null)
    useFrame(() => {
        const mode = useUI.getState().mode
        const snap = lightState(
            mode,
            mode === 'drive' || mode === 'simulate' ? frameBuffer.latest()?.snapshot : undefined,
        )
        if (previous.current === snap) return
        previous.current = snap
        const signals = snap?.junction_signals ?? []
        let count = 0
        let changed = false
        for (const { junction_id: id, timing } of signals) {
            if (timing.countdown == null) continue
            count++
            if (overrides.get(id) !== timing.countdown) changed = true
        }
        if (!changed && count === overrides.size) return
        const next = new Map<number, boolean>()
        for (const { junction_id, timing } of signals)
            if (timing.countdown != null) next.set(junction_id, timing.countdown)
        setOverrides(next)
    })
    const parts = useMemo(() => equipment(props, fixtures, overrides, props.style, props.detailed), [props.view, props.center, fixtures, overrides, props.style, props.detailed])
    return (
        <>
            <Batch name="masts" items={parts.poles}>
                <cylinderGeometry args={[0.5, 0.5, 1, 12]} />
                <meshStandardMaterial color="#acb5ba" metalness={0.48} roughness={0.52} />
            </Batch>
            <Batch name="signal surrounds" items={parts.panels}>
                <boxGeometry />
                <meshStandardMaterial color="#d3d9dc" metalness={0.35} roughness={0.5} />
            </Batch>
            <Batch name="rims" items={parts.rims}>
                <circleGeometry args={[1, 24]} />
                <meshStandardMaterial color="#080e13" />
            </Batch>
            <Batch name="left arrows" items={parts.turns}>
                <shapeGeometry args={[arrow]} />
                <meshBasicMaterial toneMapped={false} />
            </Batch>
            <Batch name="countdowns" items={parts.leds}>
                <planeGeometry />
                <meshBasicMaterial toneMapped={false} />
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
            <Batch name="cycle heads" items={parts.cycle}>
                <planeGeometry/>
                <FaceMaterial face={{kind:'cycle_lamp'}}/>
            </Batch>
            {(['wait', 'walk'] as const).map((kind) => (
                <Batch key={kind} name={kind} items={parts[kind]}>
                    <planeGeometry />
                    <FaceMaterial face={{ kind }} />
                </Batch>
            ))}
            {Array.from(parts.trays, ([sides, items]) => (
                <Batch key={sides} items={items} name="sign trays" geometry={signTray(sides)}>
                    <meshStandardMaterial color="#c7cfd4" metalness={0.32} roughness={0.52} />
                </Batch>
            ))}
            {Array.from(parts.signs, ([key, { face, items }]) => (
                <Batch key={key} items={items} name="sign faces" geometry={signPrint}>
                    <FaceMaterial
                        prints={props.style?.prints}
                        face={props.style?.country === 'CN' && face.kind === 'yield'
                            ? { kind: 'give_way_cn' }
                            : face}
                    />
                </Batch>
            ))}
        </>
    )
}
