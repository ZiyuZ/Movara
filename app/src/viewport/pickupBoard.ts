import {
    CanvasTexture,
    Mesh,
    MeshBasicMaterial,
    PlaneGeometry,
    SRGBColorSpace,
    Vector3,
    type Group,
    type Object3D,
} from 'three'
import type { EntitySnapshot } from '@/generated'
import type { Sample } from './pose'
import { variantFor } from './vehicleIdentity'
import { fitPanelFont, panelSpace } from './panelText'

type Bay = [string, number, number]
type Area = [number, number, number, number]
type Panel = {
    title: string
    subtitle: string
    heading: string
    boarding: string
    waiting: string
    passing: string
    arriving: string
    departing: string
    empty: string
    footer: string
    bays: Bay[]
    yaw: number
    length: number
    width: number
    plates: Record<string, string[]>
    approach?: Area
    guidance?: string
}

function valid(spec: Panel) {
    if (!spec || !Array.isArray(spec.bays) || !spec.bays.length || spec.bays.length > 8)
        return false
    if (
        !spec.bays.every(
            (b) =>
                Array.isArray(b) &&
                b.length === 3 &&
                typeof b[0] === 'string' &&
                Number.isFinite(b[1]) &&
                Number.isFinite(b[2]),
        )
    )
        return false
    if (
        ![spec.length, spec.width].every((v) => Number.isFinite(v) && v > 0 && v <= 200) ||
        !Number.isFinite(spec.yaw)
    )
        return false
    if (
        spec.approach != null &&
        (!Array.isArray(spec.approach) ||
            spec.approach.length !== 4 ||
            !spec.approach.every(Number.isFinite))
    )
        return false
    return [
        spec.title,
        spec.subtitle,
        spec.heading,
        spec.boarding,
        spec.waiting,
        spec.passing,
        spec.arriving,
        spec.departing,
        spec.empty,
        spec.footer,
    ].every((s) => typeof s === 'string' && s.length <= 80)
}

function assignedBay(bays: Bay[], actor: EntitySnapshot) {
    const target = actor.service_target
    if (!target) return -1
    return bays.findIndex(([, x, y]) => Math.hypot(target.x - x, target.y - y) < 1.5)
}

// Only advertise a reservation after the car has entered the designated
// approach. A passing vehicle on a public road must not trigger a message.
export function bayApproaches(
    spec: Pick<Panel, 'bays' | 'approach'>,
    actors: readonly EntitySnapshot[],
) {
    const result = new Map<number, EntitySnapshot>()
    if (!spec.approach) return result
    const [west, south, east, north] = spec.approach
    for (const actor of actors) {
        if (!actor.kind.endsWith('Vehicle') || actor.motion_status !== 'Active') continue
        const { x, y } = actor.pose.position
        if (x < west || y < south || x > east || y > north) continue
        const i = assignedBay(spec.bays, actor)
        if (i < 0) continue
        const [, bx, by] = spec.bays[i]
        const previous = result.get(i)?.pose.position
        if (!previous || Math.hypot(x - bx, y - by) < Math.hypot(previous.x - bx, previous.y - by))
            result.set(i, actor)
    }
    return result
}

// Use the snapshot even for a mid-trip join or a backward seek. A car
// crossing the stand at constant speed has no inferred pickup intent.
export function bayStatus(actor: EntitySnapshot) {
    if (actor.doors?.fraction.some((x) => x > 0.04)) return 'boarding'
    if (Math.abs(actor.speed) < 0.12) return 'waiting'
    const { linear_velocity: v, acceleration: a } = actor
    const longitudinal = (a.x * v.x + a.y * v.y) / Math.abs(actor.speed)
    if (longitudinal > 0.25) return 'departing'
    if (longitudinal < -0.25 || actor.brake_light) return 'arriving'
    return 'passing'
}

// Bay coordinates use the same metre-based, Z-up frame as the snapshot.
// Associate each car with at most one bay. Prefer cars that are loading,
// then a stationary car, then the closest approach to the boarding point.
export function bayVehicles(
    spec: Pick<Panel, 'bays' | 'length' | 'width' | 'yaw'>,
    actors: readonly EntitySnapshot[],
) {
    const result = new Map<
        number,
        { actor: EntitySnapshot; status: ReturnType<typeof bayStatus>; score: number }
    >()
    const u = Math.cos(spec.yaw),
        v = Math.sin(spec.yaw)
    for (const actor of actors) {
        if (!actor.kind.endsWith('Vehicle') || actor.motion_status !== 'Active') continue
        const { x, y } = actor.pose.position
        const destination = assignedBay(spec.bays, actor)
        let bay = -1,
            best = Infinity
        for (let i = 0; i < spec.bays.length; i++) {
            if (destination >= 0 && i !== destination) continue
            const dx = x - spec.bays[i][1],
                dy = y - spec.bays[i][2]
            const along = dx * u + dy * v,
                across = dy * u - dx * v
            if (Math.abs(along) > spec.length * 0.5 || Math.abs(across) > spec.width * 0.5) continue
            const d = along * along + across * across
            if (d < best) {
                best = d
                bay = i
            }
        }
        if (bay < 0) continue
        const status = bayStatus(actor)
        const score =
            (status === 'boarding' ? 0 : status === 'waiting' ? 1 : destination === bay ? 2 : 3) +
            best / (spec.length ** 2 + spec.width ** 2)
        if ((result.get(bay)?.score ?? Infinity) > score) result.set(bay, { actor, status, score })
    }
    return result
}

type State = ReturnType<typeof bayStatus> | 'empty'
type Row = { name: string; plate: string; state: State }
type Layout = 'portrait' | 'concourse' | 'dispatch'

function surface(layout: Layout, spec: Panel, indices: number[], aspect: number) {
    const gate = layout === 'dispatch'
    const wide = layout === 'concourse'
    const canvas = document.createElement('canvas')
    canvas.width = wide ? 1152 : gate ? 640 : 540
    canvas.height = wide ? 570 : gate ? 300 : 960
    const ctx = canvas.getContext('2d')
    if (!ctx) return
    const { w, h, sx, sy } = panelSpace(canvas.width, canvas.height, aspect)
    ctx.scale(sx, sy)
    const map = new CanvasTexture(canvas)
    map.colorSpace = SRGBColorSpace
    map.anisotropy = 4
    const mat = new MeshBasicMaterial({ map, toneMapped: false })
    const geometry = new PlaneGeometry(1, 1)
    let stamp = ''
    function draw(present: Row[], approaching: Row[]) {
        if (!ctx) return
        const rows = indices.map((i) => (gate ? approaching[i] : present[i]))
        const label = JSON.stringify(rows)
        if (label === stamp) return
        stamp = label
        const text = (
            s: string,
            x: number,
            y: number,
            font: number,
            color = '#f1f7ef',
            max = w - 40,
        ) => {
            fitPanelFont(ctx, s, font, max, '"Microsoft YaHei", "PingFang SC", sans-serif')
            ctx.fillStyle = color
            ctx.fillText(s, x, y)
        }
        ctx.fillStyle = '#0d1e2f'
        ctx.fillRect(0, 0, w, h)
        function plate(id: string, x: number, y: number, width: number, height: number) {
            if (!ctx) return
            const green = id.length === 8 && id[0] !== '#'
            ctx.fillStyle = green ? '#82edb4' : '#205bbd'
            ctx.fillRect(x, y, width, height)
            text(
                id,
                x + width * 0.055,
                y + height * 0.732,
                Math.round(height * 0.61),
                green ? '#0c342a' : 'white',
                width * 0.89,
            )
        }
        if (gate) {
            const pitch = h / rows.length
            rows.forEach(({ name, plate: id, state }, i) => {
                const y = i * pitch
                ctx.fillStyle = i % 2 ? '#142936' : '#1c3749'
                ctx.fillRect(2, y, w - 4, pitch - 4)
                if (state !== 'empty') plate(id, 16, y + pitch * 0.19, 329, pitch * 0.6)
                else text('—', 153, y + pitch * 0.62, 42, '#75a4ad')
                text(
                    [typeof spec.guidance === 'string' ? spec.guidance : '→', name].join(' '),
                    370,
                    y + pitch * 0.676,
                    Math.min(62, pitch * 0.51),
                    state === 'empty' ? '#9fb8bf' : 'white',
                    242,
                )
            })
        } else {
            const columns = wide ? Math.min(3, rows.length) : Math.min(2, rows.length)
            const lines = Math.ceil(rows.length / columns)
            const top = wide ? 72 : 108,
                dx = w / columns,
                dy = (h - top - 62) / lines
            ctx.fillStyle = '#176858'
            ctx.fillRect(0, 0, w, top)
            text(spec.title, 20, 54, 39, '#f1f7ef', (wide ? w * 0.56 : w) - 40)
            text(spec.subtitle, wide ? w * 0.56 : 20, wide ? 50 : 90, 25, '#c8fff0',
                wide ? w * 0.44 - 20 : w - 40)
            rows.forEach(({ name, plate: id, state }, i) => {
                // A1/B1/C1 share the upper row of the landscape board.
                const col = wide ? Math.floor(i / lines) : i % columns
                const row = wide ? i % lines : Math.floor(i / columns)
                const x = col * dx,
                    y = top + row * dy
                ctx.fillStyle = (col + row) % 2 ? '#172b40' : '#122338'
                ctx.fillRect(x + 1, y + 3, dx - 3, dy - 4)
                text(name, x + 18, y + dy * 0.25, 43, '#ecf9ff', 75)
                text(
                    spec[state],
                    x + dx * 0.48,
                    y + dy * 0.236,
                    29,
                    state === 'boarding' ? '#ffdf68' : '#88c9bc',
                    dx * 0.48,
                )
                if (state !== 'empty')
                    plate(id, x + 16, y + dy * 0.36, dx - 32, Math.min(dy * 0.37, dx * 0.225))
                else text('—', x + dx * 0.43, y + dy * 0.61, 35, '#547183')
                if (
                    !wide &&
                    dy > 198 &&
                    approaching[indices[i]].state !== 'empty' &&
                    id !== approaching[indices[i]].plate
                ) {
                    const other = approaching[indices[i]]
                    text(
                        spec.arriving + '   ' + other.plate,
                        x + 16,
                        y + dy * 0.89,
                        22,
                        '#b0e4f1',
                        dx - 32,
                    )
                }
            })
            text(spec.footer, 20, h - 21, 25, '#a2c4ca')
        }
        map.needsUpdate = true
    }
    return { mat, geometry, draw }
}

// Share geometry, texture and updates for each display format. The host
// model owns the resources and releases them when the project unloads.
export function pickupBoard(model: Group) {
    const spec: Panel = model.userData.movaraPickup
    if (!valid(spec)) return
    const sites: Object3D[] = []
    model.traverse((node) => {
        if (
            node.userData.movara === 'pickup' &&
            Number.isFinite(node.userData.yaw) &&
            sites.length < 32
        )
            sites.push(node)
    })
    if (!sites.length) return
    const surfaces = new Map<string, NonNullable<ReturnType<typeof surface>>>()
    const locations: Vector3[] = []
    for (const node of sites) {
        const props = node.userData
        const layout: Layout =
            props.layout === 'concourse' || props.layout === 'dispatch' ? props.layout : 'portrait'
        const indices = spec.bays.flatMap(([name], i) =>
            layout === 'dispatch' && (!Array.isArray(props.bays) || !props.bays.includes(name))
                ? []
                : [i],
        )
        if (!indices.length) continue
        const size = (value: number, fallback: number) =>
            Number.isFinite(value) && value > 0 && value <= 16 ? value : fallback
        const width = size(props.width, 1.075)
        const height = size(props.height, 1.935)
        const aspect = width / height
        if (!(aspect > 0 && Number.isFinite(Math.max(aspect, 1 / aspect) * 1152))) continue
        const id = layout + indices.join('-') + '/' + aspect
        const display = surfaces.get(id) ?? surface(layout, spec, indices, aspect)
        if (!display) continue
        surfaces.set(id, display)
        const mesh = new Mesh(display.geometry, display.mat)
        mesh.rotation.y = props.yaw
        mesh.scale.set(width, height, 1)
        node.add(mesh)
        locations.push(node.getWorldPosition(new Vector3()))
    }
    const row = (name: string, actor?: EntitySnapshot, state: State = 'empty'): Row => {
        if (!actor) return { name, plate: '—', state: 'empty' }
        const codes = actor.vehicle_model && spec.plates?.[actor.vehicle_model]
        const code =
            Array.isArray(codes) && codes.length
                ? codes[variantFor(actor.id) % codes.length]
                : undefined
        return { name, plate: typeof code === 'string' ? code.slice(0, 14) : '#' + actor.id, state }
    }
    let last = -Infinity
    function update(actors: readonly EntitySnapshot[]) {
        const approaching = bayApproaches(spec, actors)
        const arriving = spec.bays.map(([label], i) => row(label, approaching.get(i), 'arriving'))
        const occupants = bayVehicles(spec, actors)
        const present = spec.bays.map(([label], i) => {
            const v = occupants.get(i)
            return v ? row(label, v.actor, v.status) : arriving[i]
        })
        for (const display of surfaces.values()) display.draw(present, arriving)
    }
    update([])
    return (eye: Vector3, sample?: Sample) => {
        const time = sample?.time ?? 0
        if (
            (time >= last && time - last < 0.25) ||
            locations.every((p) => p.distanceToSquared(eye) > 160 * 160)
        )
            return
        update(sample?.to.snapshot.entities ?? [])
        last = time
    }
}
