import { useTranslation } from 'react-i18next'
import { useLayoutEffect, useState, useRef, useMemo } from 'react'
import { useThree } from '@react-three/fiber'
import { sectionEdits } from './Templates'
import { Tangents } from './Alignment'
import { ConnectorOverlay } from './Connections'
import { DraftLine } from './DraftLine'
import { MapLabel } from '@/viewport/Labels'
import { Plane, Raycaster, Vector2, Vector3, ArcCurve } from 'three'
import { toThree, toMovara } from '@/lib/coords'
import { roadShortcut, type RoadEditor } from './useRoad'
import type { RoadSummary, Vec3 } from '@/generated'

type XY = [number, number]
type Cursor = { point: XY; snapped: boolean; station?: number }
const xy = (p: Vec3): XY => [p.x, p.y]
function nearest(road: RoadSummary, x: number, y: number) {
    let distance = Infinity,
        station = 0
    const path = road.path
    for (let i = 1; i < path.length; i++) {
        const a = path[i - 1],
            b = path[i],
            dx = b.x - a.x,
            dy = b.y - a.y
        const t = Math.min(
            1,
            Math.max(0, ((x - a.x) * dx + (y - a.y) * dy) / (dx * dx + dy * dy || 1)),
        )
        const d = (x - a.x - dx * t) ** 2 + (y - a.y - dy * t) ** 2
        if (d < distance) {
            distance = d
            station = i - 1 + t
        }
    }
    const i = Math.min(path.length - 2, Math.floor(station))
    const a = path[i],
        b = path[i + 1]
    return {
        distance: Math.sqrt(distance),
        station: (road.length * station) / (path.length - 1),
        point: [a.x + (b.x - a.x) * (station - i), a.y + (b.y - a.y) * (station - i)] as XY,
        z: a.z + (b.z - a.z) * (station - i),
    }
}
// Fit the same three-point circle as DrawRoad. Degenerate picks stay a polyline
// until the server validates the final transaction.
function arc(points: Vector3[]) {
    const [a, b, c] = points
    const u = b.x - a.x,
        v = b.z - a.z,
        w = c.x - a.x,
        h = c.z - a.z
    const cross = u * h - v * w
    if (Math.abs(cross) < 1e-6) return points
    const x = a.x + ((u * u + v * v) * h - (w * w + h * h) * v) / (2 * cross)
    const z = a.z + ((w * w + h * h) * u - (u * u + v * v) * w) / (2 * cross)
    const angle = (p: Vector3) => Math.atan2(p.z - z, p.x - x)
    const curve = new ArcCurve(x, z, Math.hypot(a.x - x, a.z - z), angle(a), angle(c), cross < 0)
    return [
        ...curve.getPoints(64).map((p, i) => new Vector3(p.x, a.y + ((c.y - a.y) * i) / 64, p.y)),
        ...points.slice(3),
    ]
}
function move(editor: RoadEditor, r: RoadSummary, index: number, p: XY) {
    const id = r.id
    if (r.imported) {
        const [x, y] = r.controls[index],
            [dx, dy] = r.offsets[index]
        editor.submit([
            { kind: 'move_reference_point', id, index, offset: [dx + p[0] - x, dy + p[1] - y] },
        ])
    } else {
        const points = r.controls.slice()
        points[index] = p
        if (
            r.controls.length > 2 &&
            r.controls[0].every((n, i) => n === r.controls.at(-1)![i]) &&
            (index === 0 || index === points.length - 1)
        )
            points[0] = points[points.length - 1] = p
        if (r.axis === 'Arc' || (r.axis === 'Line' && points.length > 2)) {
            const end = r.axis === 'Arc' ? 2 : 1
            editor.submit([
                {
                    kind: 'road',
                    id,
                    start: points[0],
                    through: end === 2 ? points[1] : null,
                    end: points[end],
                    extensions: points.slice(end + 1),
                    crossing: r.crossing,
                },
            ])
            return
        }
        editor.submit([{ kind: 'road_path', id, points, radii: r.radii, tangents: r.tangents }])
    }
}
function marker(p: Vector3, key: number, hot: boolean, label?: string) {
    return (
        <MapLabel
            key={key}
            position={p}
            className={'road-node' + (hot ? ' snapped' : '')}
            label={label}
        />
    )
}

export function RoadOverlay({ editor, center }: { editor: RoadEditor; center: Vector3 }) {
    const { t } = useTranslation()
    const canvas = useThree((s) => s.gl.domElement)
    const get = useThree((s) => s.get)
    const { state, road, tool, options: o } = editor
    const extending = tool === 'extend' || tool === 'prepend'
    const current = useRef(editor)
    current.current = editor
    const [points, setPoints] = useState<XY[]>([])
    const [cursor, hover] = useState<Cursor>()
    const [moving, drag] = useState<number>()
    const local = (p: XY, z = 0) => toThree({ x: p[0], y: p[1], z }).sub(center)
    const line = useMemo(() => road?.path.map((p) => toThree(p).sub(center)), [road, center])
    useLayoutEffect(() => {
        if (!state) return
        const { roads, junctions } = state
        const ray = new Raycaster(),
            plane = new Plane(new Vector3(0, 1, 0), center.y)
        const mouse = new Vector2()
        let pressed: Vector2 | undefined, index: number | undefined
        let anchors: XY[] = []
        let elevation = 0
        let captured: number | undefined
        function release() {
            if (captured !== undefined && canvas.hasPointerCapture(captured))
                canvas.releasePointerCapture(captured)
            captured = undefined
        }
        const clear = () => {
            release()
            anchors = []
            index = undefined
            pressed = undefined
            elevation = 0
            setPoints([])
            hover(undefined)
            drag(undefined)
        }
        clear()
        if (extending && road) {
            const end = tool === 'extend' ? road.path.at(-1)! : road.path[0]
            elevation = end.z
            anchors = [xy(end)]
            setPoints(anchors)
        }
        const cancel = () => {
            clear()
            current.current.setTool('select')
        }
        const pos = (e: PointerEvent) => new Vector2(e.clientX, e.clientY)
        function locate(e: PointerEvent) {
            const rect = canvas.getBoundingClientRect(),
                camera = get().camera
            mouse.set(
                (2 * (e.clientX - rect.left)) / rect.width - 1,
                1 - (2 * (e.clientY - rect.top)) / rect.height,
            )
            ray.setFromCamera(mouse, camera)
            plane.constant = center.y - elevation
            // Both representations use the same elevated road triangles.
            const mesh =
                index === undefined && tool !== 'draw' && tool !== 'ring' && tool !== 'highway'
                    ? get().scene.getObjectByName('road-bed')
                    : undefined
            const surface = mesh && ray.intersectObject(mesh, false)[0]?.point
            const hit = surface ?? ray.ray.intersectPlane(plane, new Vector3())
            if (!hit) return
            const { x, y, z } = toMovara(hit.add(center))
            const px =
                (2 / (rect.height * camera.projectionMatrix.elements[5])) *
                ('isOrthographicCamera' in camera ? 1 : ray.ray.origin.distanceTo(hit.sub(center)))
            return { x, y, px, z: surface ? z : undefined }
        }
        function handle(e: PointerEvent) {
            if (!road || road.read_only || tool !== 'select') return -1
            const bounds = canvas.getBoundingClientRect()
            return road.controls.findIndex(([x, y]) => {
                const v = local([x, y], nearest(road, x, y).z).project(get().camera)
                return (
                    Math.hypot(
                        ((v.x + 1) * bounds.width) / 2 + bounds.left - e.clientX,
                        ((1 - v.y) * bounds.height) / 2 + bounds.top - e.clientY,
                    ) < 10
                )
            })
        }
        const stationTool = [
            'split',
            'taper',
            'insert',
            'board',
            'crosswalk',
            'stencil',
            'ramp',
        ].includes(tool)
        function snap({ x, y, px }: { x: number; y: number; px: number }, shift: boolean): Cursor {
            if (stationTool && road) {
                const p = nearest(road, x, y)
                if (
                    p.distance > Math.max(px * 14, road.width * Math.max(road.left, road.right) + 4)
                )
                    return { point: [x, y], snapped: false }
                return { point: p.point, station: p.station, snapped: true }
            }
            let limit = Math.min(px * 12, 8),
                point: XY = [x, y]
            let snapped = false
            const test = (q: XY) => {
                const d = Math.hypot(q[0] - x, q[1] - y)
                if (d < limit) {
                    limit = d
                    point = q
                    snapped = true
                }
            }
            for (const j of junctions) test(xy(j.center))
            for (const r of roads) {
                if (r.read_only || (index !== undefined && road === r)) continue
                test(xy(r.path[0]))
                test(xy(r.path[r.path.length - 1]))
            }
            if (!snapped && tool !== 'ring')
                for (const r of roads) {
                    if (r.read_only || (index !== undefined && road === r)) continue
                    test(nearest(r, x, y).point)
                }
            const anchor = index !== undefined ? road?.controls[index] : anchors.at(-1)
            if (anchor && (!snapped || shift)) {
                const [a, b] = anchor
                if (shift || Math.min(Math.abs(x - a), Math.abs(y - b)) < px * 5) {
                    point = Math.abs(x - a) > Math.abs(y - b) ? [point[0], b] : [a, point[1]]
                    snapped = true
                }
            }
            return { point, snapped }
        }
        function down(e: PointerEvent) {
            if (e.button === 2 && (tool !== 'select' || index !== undefined)) {
                e.stopImmediatePropagation()
                cancel()
                return
            }
            if (captured !== undefined || e.button !== 0 || current.current.pending) return
            pressed = pos(e)
            const i = handle(e)
            if (i >= 0 && road) {
                index = i
                drag(i)
                elevation = nearest(road, ...road.controls[i]).z
            }
            if (tool !== 'select' || index !== undefined) {
                e.stopImmediatePropagation()
                canvas.setPointerCapture(e.pointerId)
                captured = e.pointerId
            }
        }
        function update(e: PointerEvent) {
            if (captured !== undefined && captured !== e.pointerId) return
            if (tool === 'select' && index === undefined) {
                canvas.style.cursor = handle(e) >= 0 ? 'grab' : ''
                return
            }
            const p = locate(e)
            if (p) {
                const next = snap(p, e.shiftKey)
                hover(road && stationTool && !next.snapped ? undefined : next)
            }
        }
        function up(e: PointerEvent) {
            if (e.button !== 0 || !pressed || (captured !== undefined && captured !== e.pointerId))
                return
            release()
            const ed = current.current,
                opts = ed.options
            const travel = pressed.distanceTo(pos(e))
            pressed = undefined
            if (index !== undefined || tool !== 'select') e.stopImmediatePropagation()
            const hit = locate(e)
            if (!hit || ed.pending) {
                clear()
                return
            }
            if (index !== undefined) {
                if (road) {
                    ed.setAnchor(index)
                    if (travel > 2) move(ed, road, index, snap(hit, e.shiftKey).point)
                }
                clear()
                return
            }
            if (travel > 5) return
            const { point, station } = snap(hit, e.shiftKey)
            if (stationTool && station === undefined) return
            if (extending && road) {
                ed.submit([
                    tool === 'prepend'
                        ? { kind: 'prepend_road', id: road.id, start: point }
                        : { kind: 'extend_road', id: road.id, end: point },
                ])
                cancel()
            } else if (tool === 'highway') {
                if (!anchors.length) {
                    anchors = [point]
                    setPoints(anchors)
                    return
                }
                const corridor = {
                    start: anchors[0],
                    end: point,
                    lanes: opts.highwayLanes,
                    width: opts.highwayWidth,
                    median: opts.median,
                }
                ed.submit([
                    opts.urban
                        ? {
                              ...corridor,
                              kind: 'create_divided_street',
                              cycleway: opts.cycleway,
                              sidewalk: opts.sidewalk,
                          }
                        : { ...corridor, kind: 'create_highway', shoulder: opts.shoulder },
                ])
                clear()
            } else if (tool === 'ramp' && road && station !== undefined) {
                ed.submit([
                    {
                        kind: 'place_ramp',
                        id: road.id,
                        station,
                        radius: opts.rampRadius,
                        merge: opts.merge,
                        angle: (opts.rampAngle * Math.PI) / 180,
                    },
                ])
            } else if (tool === 'stencil' && road && station !== undefined) {
                ed.submit([
                    {
                        kind: 'lane_stencils',
                        id: road.id,
                        stencils: [
                            ...road.stencils,
                            {
                                station,
                                lane: opts.paintLane,
                                length: opts.paintLength,
                                kind: opts.paintKind,
                                text:
                                    opts.paintKind === 'other_stencil' ? opts.paintText.trim() : '',
                            },
                        ],
                    },
                ])
            } else if (tool === 'draw') {
                if (anchors.length < (opts.curve ? 2 : 1)) {
                    anchors = [...anchors, point]
                    setPoints(anchors)
                    return
                }
                const id = ed.state?.next_road_id
                ed.submit([
                    {
                        kind: 'draw_road',
                        start: anchors[0],
                        through: opts.curve ? anchors[1] : null,
                        end: point,
                        crossing: opts.crossing,
                        counts: [opts.right, opts.left],
                        target: null,
                        ...(!opts.autoShoulder || opts.template ? { auto_shoulder: 0 } : {}),
                    },
                    ...(id && opts.template
                        ? sectionEdits({ ...opts.template, crossing: opts.crossing }, id)
                        : []),
                ])
                clear()
            } else if (tool === 'ring') {
                ed.submit([
                    {
                        kind: 'create_roundabout',
                        center: point,
                        radius: opts.radius,
                        width: 3.5,
                        arms: opts.arms,
                        lanes: opts.lanes,
                        length: 50,
                        rotation: 0,
                        crossing: opts.crossing,
                    },
                ])
                clear()
            } else if (tool === 'board' && road && station !== undefined) {
                ed.submit([
                    {
                        kind: 'speed_boards',
                        id: road.id,
                        boards: [
                            ...road.speed_boards,
                            {
                                station,
                                side: opts.boardSide,
                                validity: [],
                                kph: opts.face === 'speed_limit' ? opts.kph : null,
                                ...(opts.face === 'speed_limit' || opts.face === 'end_speed_limit'
                                    ? {}
                                    : { face: opts.face }),
                            },
                        ],
                    },
                ])
            } else if (tool === 'insert' && road && station !== undefined) {
                ed.submit([{ kind: 'insert_road_point', id: road.id, station }])
            } else if (tool === 'crosswalk' && road && station !== undefined) {
                ed.submit([
                    {
                        kind: 'road_crosswalks',
                        id: road.id,
                        auto_width: road.crossing_width,
                        crossings: [...road.crossings, [station, opts.crossWidth]],
                    },
                ])
            } else if (tool === 'split' && road && station !== undefined) {
                let next = 1
                const ids = new Set(roads.map((r) => r.id))
                while (ids.has(String(next))) next++
                ed.submit([{ kind: 'split_road', id: road.id, station, new_id: String(next) }])
            } else if (tool === 'taper' && road && station !== undefined) {
                if (!anchors.length) {
                    anchors = [point]
                    setPoints(anchors)
                    return
                }
                ed.submit([
                    {
                        kind: 'road_lane_count',
                        road: road.id,
                        side: opts.side,
                        start: nearest(road, ...anchors[0]).station,
                        end: station,
                        count: opts.to,
                        mode: 'shared',
                    },
                ])
                clear()
            } else {
                const { x, y, px, z } = hit
                const j = junctions.find(
                    (j) =>
                        (z === undefined || Math.abs(z - j.center.z) < 2) &&
                        Math.hypot(x - j.center.x, y - j.center.y) < Math.max(7, px * 9),
                )
                if (j) {
                    ed.junctionAt(j.index)
                    return
                }
                let best = Infinity,
                    r: RoadSummary | undefined
                for (const candidate of roads) {
                    const sample = nearest(candidate, x, y)
                    const d = Math.hypot(sample.distance, z === undefined ? 0 : (sample.z - z) * 3)
                    if (
                        d < best &&
                        d <
                            Math.max(
                                px * 7,
                                candidate.width * Math.max(candidate.left, candidate.right) + 1.8,
                            )
                    ) {
                        r = candidate
                        best = d
                    }
                }
                ed.pick(r)
            }
        }
        const key = (e: KeyboardEvent) => {
            if (e.key === 'Escape' && roadShortcut(e)) cancel()
        }
        const click = (e: MouseEvent) => {
            if (tool !== 'select') e.stopImmediatePropagation()
            else if (e.detail === 2) {
                const ed = current.current
                if (ed.road) ed.pick(ed.road, true)
                else if (ed.junction) ed.junctionAt(ed.junction.index, true)
            }
        }
        canvas.style.cursor = tool === 'select' ? '' : 'crosshair'
        canvas.addEventListener('pointerdown', down, true)
        canvas.addEventListener('pointermove', update, true)
        canvas.addEventListener('pointerup', up, true)
        canvas.addEventListener('pointercancel', clear)
        canvas.addEventListener('click', click, true)
        window.addEventListener('keydown', key)
        window.addEventListener('blur', clear)
        return () => {
            release()
            canvas.style.cursor = ''
            canvas.removeEventListener('pointerdown', down, true)
            canvas.removeEventListener('pointermove', update, true)
            canvas.removeEventListener('pointerup', up, true)
            canvas.removeEventListener('pointercancel', clear)
            canvas.removeEventListener('click', click, true)
            window.removeEventListener('keydown', key)
            window.removeEventListener('blur', clear)
        }
    }, [canvas, get, center, state, tool, road, o.curve])
    const prompt =
        cursor?.station !== undefined
            ? cursor.station.toFixed(1) + ' m'
            : extending
              ? t('Pick end')
              : tool === 'ring'
                ? t('Place center')
                : tool === 'highway'
                  ? t(points.length ? 'Pick end' : 'Pick start')
                  : tool === 'draw'
                    ? t(
                          !points.length
                              ? 'Pick start'
                              : o.curve && points.length === 1
                                ? 'Pick curve point'
                                : 'Pick end',
                      )
                    : undefined
    const ghost = points.map((p) => local(p))
    if (cursor && (tool === 'draw' || tool === 'highway' || extending))
        ghost.push(local(cursor.point))
    const carriageway = o.median / 2 + o.highwayLanes * o.highwayWidth
    const streetEdge = o.cycleway || 0.85
    const verge = carriageway + (o.urban ? streetEdge + o.sidewalk : o.shoulder)
    const section = extending && road ? road : o.template
    const flipped = extending && tool !== 'extend'
    // Draw the motor edge and the edge of its paving separately. A one-way
    // road also has a strip on the empty side of the reference line.
    function previewSide(side: 0 | 1) {
        const i = flipped ? 1 - side : side
        const n = i ? o.right : o.left
        const width = section
            ? section.cycleways[i] ?? 0
            : o.autoShoulder ? (n ? 1.8 : 0.75) : 0
        let travel = 3.5 * n
        if (section) {
            const count = i ? section.right : section.left
            if ('widths' in section) {
                const start = i ? section.left : 0
                travel = section.widths.slice(start, start + count).reduce((a, b) => a + b, 0)
            } else travel = section.width * count
        }
        const sign = side ? -1 : 1
        return (
            <group key={side}>
                {draw(edge(sign * travel), width ? 1 : 2)}
                {width > 0 && draw(edge(sign * (travel + width)), 2)}
            </group>
        )
    }
    const draft = ghost.length === 3 ? arc(ghost) : ghost
    function draw(path: Vector3[], width = 2, color = '#009ba5') {
        return <DraftLine points={path} width={width} color={color} />
    }
    function edge(distance: number) {
        return draft.map((p, i) => {
            const dir = draft[Math.min(i + 1, draft.length - 1)]
                .clone()
                .sub(draft[Math.max(0, i - 1)])
                .normalize()
            return p.clone().add(new Vector3(dir.z * distance, 0, -dir.x * distance))
        })
    }
    const ring = (r: number) =>
        Array.from({ length: 81 }, (_, i) =>
            local(cursor!.point).add(
                new Vector3(r * Math.cos((i * Math.PI) / 40), 0, r * Math.sin((i * Math.PI) / 40)),
            ),
        )
    const handles =
        road?.controls.map((p, i) =>
            local(moving === i && cursor ? cursor.point : p, nearest(road, ...p).z),
        ) ?? []
    return (
        <>
            {editor.curve && <ConnectorOverlay editor={editor} center={center} />}
            {tool !== 'draw' && tool !== 'ring' && tool !== 'highway' && line && (
                <>
                    {draw(line, 3)}
                    {moving !== undefined &&
                        handles.length > 0 &&
                        draw(
                            road?.imported
                                ? [line[0], ...handles, line.at(-1)!]
                                : road?.axis === 'Arc'
                                  ? arc(handles)
                                  : handles,
                            2,
                            '#f7a920',
                        )}
                    {road &&
                        tool === 'select' &&
                        editor.anchor !== undefined &&
                        handles[editor.anchor] &&
                        moving === undefined && (
                            <Tangents
                                key={editor.anchor}
                                editor={editor}
                                road={road}
                                index={editor.anchor}
                                origin={handles[editor.anchor]}
                            />
                        )}
                    {handles.map((p, i) =>
                        marker(
                            p,
                            i,
                            i === moving || i === editor.anchor,
                            i === editor.anchor ? 'P' + (i + 1) : undefined,
                        ),
                    )}
                </>
            )}
            {(tool === 'draw' || tool === 'highway' || extending) && draft.length > 1 && (
                <>
                    {tool !== 'highway' && previewSide(0)}
                    {tool !== 'highway' && previewSide(1)}
                    {tool === 'highway' &&
                        [-1, 1].map((side) => (
                            <group key={side}>
                                {draw(edge((side * o.median) / 2), 1, '#db9514')}
                                {draw(edge(side * carriageway), 1)}
                                {draw(edge(side * verge))}
                                {o.urban &&
                                    draw(edge(side * (carriageway + streetEdge)), 1, o.cycleway ? '#42ab72' : '#009ba5')}
                            </group>
                        ))}
                    {tool !== 'highway' && draw(draft, 1, '#db9514')}
                </>
            )}
            {tool === 'ring' && cursor && (
                <>
                    {draw(ring(o.radius - 0.5))}
                    {draw(ring(o.radius), 1)}
                    {draw(ring(o.radius + 3.5 * o.lanes), 1)}
                    {draw(ring(o.radius + 3.5 * o.lanes + 0.5))}
                    {Array.from({ length: o.arms }, (_, i) => {
                        const angle = (i * 2 * Math.PI) / o.arms
                        const at = (d: number, side = 0) =>
                            local(cursor.point).add(
                                new Vector3(
                                    Math.cos(angle) * d - Math.sin(angle) * side,
                                    0,
                                    Math.sin(angle) * d + Math.cos(angle) * side,
                                ),
                            )
                        const edge = 3.5 * Math.min(4, o.lanes) + 1.8
                        return (
                            <group key={i}>
                                {draw([at(o.radius), at(o.radius + 50)], 1, '#db9514')}
                                {[-edge, edge].map((side) => (
                                    <group key={side}>
                                        {draw([at(o.radius + 3.5 * o.lanes, side), at(o.radius + 50, side)])}
                                    </group>
                                ))}
                            </group>
                        )
                    })}
                </>
            )}
            {tool === 'crosswalk' &&
                road &&
                cursor &&
                cursor.station !== undefined &&
                (() => {
                    const i = Math.min(
                        road.path.length - 2,
                        Math.floor((cursor.station / road.length) * (road.path.length - 1)),
                    )
                    const a = road.path[i],
                        b = road.path[i + 1]
                    const right = new Vector3(b.y - a.y, 0, b.x - a.x).normalize()
                    const p = local(cursor.point, nearest(road, ...cursor.point).z)
                    const along = new Vector3(right.z, 0, -right.x)
                    const outline = [
                        [-1, -1],
                        [-1, 1],
                        [1, 1],
                        [1, -1],
                        [-1, -1],
                    ].map(([u, v]) =>
                        p
                            .clone()
                            .addScaledVector(along, (u * o.crossWidth) / 2)
                            .addScaledVector(
                                right,
                                v *
                                    (road.width * (v < 0 ? road.left : road.right) +
                                        (road.cycleways[v < 0 ? 0 : 1] ?? 0)),
                            ),
                    )
                    return draw(outline, 3, '#ffa720')
                })()}
            {points.map((p, i) => marker(local(p), i, false))}
            {cursor &&
                marker(
                    local(cursor.point, road ? nearest(road, ...cursor.point).z : 0),
                    -1,
                    cursor.snapped,
                    prompt,
                )}
        </>
    )
}
