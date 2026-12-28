import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import {
    ArrowUpRight,
    Car,
    CircleDot,
    CircleGauge,
    Compass,
    Crosshair,
    Footprints,
    Keyboard,
    Layers,
    LocateFixed,
    Map,
    Maximize,
    Pause,
    Play,
    Radar,
    Route,
    Scissors,
    Search,
    SkipForward,
    SlidersHorizontal,
    Spline,
    TrafficCone,
    Trash2,
    TrendingUp,
    type LucideIcon,
} from 'lucide-react'
import type {
    EntitySnapshot,
    JunctionSummary,
    NetworkView,
    RoadSummary,
} from '@/generated'
import { usePlacement } from '@/events/placement'
import { changeView, navigate, selectEntity, selectJunction, setProjection, useCamera } from '@/store/camera'
import { frameBuffer } from '@/store/frameBuffer'
import { report } from '@/store/notices'
import { usePreferences } from '@/store/preferences'
import { useUI } from '@/store/uiStore'
import { canvasRect, projectScreen } from '@/store/viewport'
import { submit, useWritable } from './Interventions'
import type { WorkspaceData } from './useWorkspace'

type Target =
    | { kind: 'entity'; entity: EntitySnapshot }
    | { kind: 'junction'; id: number; summary?: JunctionSummary }
    | { kind: 'road'; road: RoadSummary }
    | { kind: 'canvas' }

type MenuState = {
    x: number
    y: number
    target: Target
}

type MenuEntry =
    | { type: 'divider' }
    | {
          type: 'item'
          label: string
          icon: LucideIcon
          shortcut?: string
          destructive?: boolean
          disabled?: boolean
          active?: boolean
          onSelect: () => void
      }

function pointToSegmentDist(
    px: number,
    py: number,
    ax: number,
    ay: number,
    bx: number,
    by: number,
) {
    const dx = bx - ax
    const dy = by - ay
    const lenSq = dx * dx + dy * dy
    const t = lenSq > 1e-6 ? Math.max(0, Math.min(1, ((px - ax) * dx + (py - ay) * dy) / lenSq)) : 0
    return Math.hypot(px - (ax + dx * t), py - (ay + dy * t))
}

function hitTest(
    mx: number,
    my: number,
    data: WorkspaceData,
    view: NetworkView,
): Target {
    const mode = useUI.getState().mode
    if (mode === 'simulate' || mode === 'drive') {
        const frame = frameBuffer.latest()
        if (frame) {
            let bestEntity: EntitySnapshot | undefined
            let bestDist = 26
            for (const entity of frame.snapshot.entities) {
                const pt = projectScreen(entity.pose.position)
                if (!pt) continue
                const d = Math.hypot(pt[0] - mx, pt[1] - my)
                if (d < bestDist) {
                    bestDist = d
                    bestEntity = entity
                }
            }
            if (bestEntity) return { kind: 'entity', entity: bestEntity }
        }
    }

    let bestJunction: number | undefined
    let bestJDist = 24
    for (const [key, center] of Object.entries(view.junction_centers)) {
        const pt = projectScreen(center)
        if (!pt) continue
        const d = Math.hypot(pt[0] - mx, pt[1] - my)
        if (d < bestJDist) {
            bestJDist = d
            bestJunction = Number(key)
        }
    }
    if (bestJunction !== undefined) {
        const summary =
            mode === 'road'
                ? data.road.state?.junctions.find((j) => j.index === bestJunction)
                : undefined
        return { kind: 'junction', id: bestJunction, summary }
    }

    if (mode === 'road' && data.road.state?.roads.length) {
        let bestRoad: RoadSummary | undefined
        let bestRDist = 16
        for (const road of data.road.state.roads) {
            const pts = road.path.map(projectScreen)
            for (let i = 1; i < pts.length; i++) {
                const a = pts[i - 1]
                const b = pts[i]
                if (!a || !b) continue
                const d = pointToSegmentDist(mx, my, a[0], a[1], b[0], b[1])
                if (d < bestRDist) {
                    bestRDist = d
                    bestRoad = road
                }
            }
        }
        if (bestRoad) return { kind: 'road', road: bestRoad }
    }

    return { kind: 'canvas' }
}

export function ViewportContextMenu({
    containerRef,
    data,
    view,
}: {
    containerRef: React.RefObject<HTMLDivElement | null>
    data: WorkspaceData
    view?: NetworkView
}) {
    const { t } = useTranslation()
    const [menu, setMenu] = useState<MenuState | null>(null)
    const [pos, setPos] = useState<{ left: number; top: number } | null>(null)
    const menuRef = useRef<HTMLDivElement>(null)
    const latest = useRef({ data, view })
    latest.current = { data, view }

    const mode = useUI((s) => s.mode)
    const projectId = useUI((s) => s.projectId)
    const projection = useCamera((s) => s.projection)
    const drivePip = usePreferences((s) => s.drivePip)
    const writable = useWritable()

    // Dismiss on mode/project change
    useEffect(() => {
        setMenu(null)
    }, [mode, projectId])

    // Detect clean right-clicks (travel <= 4px) on the WebGL/WebGPU canvas without blocking right-drag orbit
    // or Road sub-tool right-click cancellation.
    useEffect(() => {
        const container = containerRef.current
        if (!container) return
        let armed: { x: number; y: number; time: number } | null = null

        function isBlocked() {
            if (useCamera.getState().view === 'fly') return true
            const { data: d, view: v } = latest.current
            if (!v || d.empty || d.welcome) return true
            const ui = useUI.getState()
            if (ui.mode === 'road' && d.road.tool !== 'select') return true
            if (usePlacement.getState().picking || d.traffic.walk.edit?.picking) return true
            return false
        }

        function onDown(e: PointerEvent) {
            if (e.button !== 2) {
                armed = null
                return
            }
            if (!(e.target instanceof HTMLCanvasElement) || isBlocked()) {
                armed = null
                return
            }
            armed = { x: e.clientX, y: e.clientY, time: performance.now() }
        }

        function onUp(e: PointerEvent) {
            if (!armed || e.button !== 2) return
            const start = armed
            armed = null
            if (isBlocked()) return
            const travel = Math.hypot(e.clientX - start.x, e.clientY - start.y)
            if (travel > 4 || performance.now() - start.time > 600) return
            const { data: d, view: v } = latest.current
            const cRect = canvasRect()
            const vpRect = container?.getBoundingClientRect()
            if (!v || !cRect || !vpRect) return
            const mx = e.clientX - cRect.left
            const my = e.clientY - cRect.top
            const target = hitTest(mx, my, d, v)
            setMenu({
                x: e.clientX - vpRect.left,
                y: e.clientY - vpRect.top,
                target,
            })
        }

        function onWheel() {
            setMenu(null)
        }

        container.addEventListener('pointerdown', onDown)
        window.addEventListener('pointerup', onUp)
        container.addEventListener('wheel', onWheel, { passive: true })
        return () => {
            container.removeEventListener('pointerdown', onDown)
            window.removeEventListener('pointerup', onUp)
            container.removeEventListener('wheel', onWheel)
        }
    }, [containerRef])

    // Dismiss on outside click, Escape, or window blur
    useEffect(() => {
        if (!menu) return
        function onPointerDown(e: PointerEvent) {
            if (menuRef.current && e.target instanceof Node && menuRef.current.contains(e.target))
                return
            setMenu(null)
        }
        function onKey(e: KeyboardEvent) {
            if (e.key === 'Escape') {
                e.preventDefault()
                e.stopPropagation()
                setMenu(null)
            }
        }
        function onBlur() {
            setMenu(null)
        }
        window.addEventListener('pointerdown', onPointerDown, true)
        window.addEventListener('keydown', onKey, true)
        window.addEventListener('blur', onBlur)
        return () => {
            window.removeEventListener('pointerdown', onPointerDown, true)
            window.removeEventListener('keydown', onKey, true)
            window.removeEventListener('blur', onBlur)
        }
    }, [menu])

    // Clamp menu position inside viewport bounds
    useLayoutEffect(() => {
        if (!menu || !menuRef.current || !containerRef.current) {
            setPos(null)
            return
        }
        const vp = containerRef.current.getBoundingClientRect()
        const box = menuRef.current.getBoundingClientRect()
        const left = Math.max(8, Math.min(menu.x, vp.width - box.width - 8))
        const top = Math.max(8, Math.min(menu.y, vp.height - box.height - 8))
        setPos({ left, top })
    }, [menu, containerRef])

    if (!menu || !view) return null

    const close = () => setMenu(null)
    const run = (fn: () => void) => () => {
        close()
        fn()
    }

    const entries: MenuEntry[] = []
    let heading = t('Viewport')

    if (menu.target.kind === 'entity') {
        const entity = menu.target.entity
        const frame = frameBuffer.latest()
        const isEgo = frame?.ego_entity_id === entity.id
        const driving = entity.control_mode === 'ExternalControl'
        const ego = frame?.snapshot.entities.find((e) => e.id === frame.ego_entity_id)
        const canTakeover =
            writable &&
            entity.motion_status === 'Active' &&
            (!ego || ego.control_mode === 'CoreRuleCruise' || driving)
        const kindLabel = isEgo
            ? t('Ego')
            : entity.kind === 'Pedestrian'
              ? t('Pedestrian')
              : entity.kind === 'Cyclist'
                ? t('Cyclist')
                : t('Vehicle')
        heading = `${kindLabel} #${entity.id} · ${Math.round(Math.abs(entity.speed * 3.6))} km/h`

        entries.push(
            {
                type: 'item',
                label: t('Select & inspect'),
                icon: Crosshair,
                onSelect: run(() => selectEntity(entity.id, 1)),
            },
            {
                type: 'item',
                label: t('Focus selection'),
                icon: LocateFixed,
                onSelect: run(() => selectEntity(entity.id, 2)),
            },
            {
                type: 'item',
                label: t('Follow actor'),
                icon: Car,
                onSelect: run(() => {
                    selectEntity(entity.id, 1)
                    if (useUI.getState().mode !== 'drive') useUI.getState().switchMode('drive')
                    changeView('chase')
                }),
            },
            {
                type: 'item',
                label: driving ? t('Hand Back') : t('Drive and take over'),
                icon: CircleGauge,
                disabled: !canTakeover,
                onSelect: run(() => {
                    selectEntity(entity.id, 1)
                    if (useUI.getState().mode === 'simulate') {
                        useUI.getState().switchMode('drive')
                        if (driving) return
                    }
                    if (driving) data.driving.release()
                    submit(data, {
                        SetEgoControlMode: {
                            entity_id: entity.id,
                            mode: driving ? 'CoreRuleCruise' : 'ExternalControl',
                        },
                    })
                }),
            },
        )
    } else if (menu.target.kind === 'junction') {
        const jId = menu.target.id
        const summary = menu.target.summary
        heading = `${t('Junction')} ${jId}`

        entries.push(
            {
                type: 'item',
                label: t('Select junction'),
                icon: Crosshair,
                onSelect: run(() => selectJunction(jId, 1)),
            },
            {
                type: 'item',
                label: t('Focus junction'),
                icon: LocateFixed,
                onSelect: run(() => selectJunction(jId, 2)),
            },
        )

        if (mode === 'traffic') {
            const hasTiming = !!data.traffic.state?.timings[jId]
            entries.push({ type: 'divider' })
            if (hasTiming) {
                entries.push({
                    type: 'item',
                    label: t('Edit signal timing'),
                    icon: SlidersHorizontal,
                    onSelect: run(() => selectJunction(jId, 2)),
                })
            } else {
                entries.push({
                    type: 'item',
                    label: t('Edit junction'),
                    icon: TrafficCone,
                    onSelect: run(() => {
                        data.navigate(() => {
                            useUI.getState().switchMode('road')
                            selectJunction(jId, 2)
                        })
                    }),
                })
            }
        } else if (mode === 'road' && summary && !summary.read_only && data.road.state?.editable) {
            const isSignals = summary.control === 'signals'
            entries.push(
                { type: 'divider' },
                {
                    type: 'item',
                    label: isSignals ? t('Uncontrolled') : t('Signals'),
                    icon: TrafficCone,
                    disabled: data.road.pending,
                    onSelect: run(() => {
                        data.road.junctionAt(jId)
                        data.road.submit([
                            {
                                kind: 'junction_control',
                                id: summary.id,
                                control: isSignals ? 'uncontrolled' : 'signals',
                            },
                        ])
                    }),
                },
            )
        } else if (mode === 'simulate' || mode === 'drive') {
            const signal = frameBuffer
                .latest()
                ?.snapshot.junction_signals.find((s) => s.junction_id === jId)
            if (signal) {
                entries.push(
                    { type: 'divider' },
                    {
                        type: 'item',
                        label: t('Next Phase'),
                        icon: SkipForward,
                        disabled: !writable || !signal.phase.endsWith('Green'),
                        onSelect: run(() =>
                            submit(data, {
                                AdvanceJunctionSignalPhase: { junction_id: jId },
                            }),
                        ),
                    },
                    {
                        type: 'item',
                        label:
                            signal.override_mode === 'HoldAllRed'
                                ? t('Automatic')
                                : t('Hold all red'),
                        icon: TrafficCone,
                        disabled: !writable,
                        onSelect: run(() =>
                            submit(data, {
                                SetJunctionSignal: {
                                    junction_id: jId,
                                    timing: signal.timing,
                                    override_mode:
                                        signal.override_mode === 'HoldAllRed'
                                            ? 'Auto'
                                            : 'HoldAllRed',
                                },
                            }),
                        ),
                    },
                )
            }
        }
    } else if (menu.target.kind === 'road') {
        const road = menu.target.road
        const editable = !!data.road.state?.editable && !road.read_only
        heading = `${t('Road')} ${road.id}`

        entries.push(
            {
                type: 'item',
                label: t('Select road'),
                icon: Crosshair,
                onSelect: run(() => data.road.pick(road)),
            },
            {
                type: 'item',
                label: t('Focus selection'),
                icon: LocateFixed,
                onSelect: run(() => data.road.pick(road, true)),
            },
        )

        if (editable) {
            entries.push({ type: 'divider' })
            if (!road.imported && !road.roundabout) {
                entries.push(
                    {
                        type: 'item',
                        label: t('Split road'),
                        icon: Scissors,
                        disabled: data.road.pending,
                        onSelect: run(() => {
                            data.road.pick(road)
                            data.road.setTool('split')
                        }),
                    },
                    {
                        type: 'item',
                        label: t('Extend end'),
                        icon: ArrowUpRight,
                        disabled: data.road.pending,
                        onSelect: run(() => {
                            data.road.pick(road)
                            data.road.setTool('extend')
                        }),
                    },
                    {
                        type: 'item',
                        label: t('Add crosswalk'),
                        icon: Footprints,
                        disabled: data.road.pending,
                        onSelect: run(() => {
                            data.road.pick(road)
                            data.road.setTool('crosswalk')
                        }),
                    },
                )
            }
            if (road.profile) {
                entries.push({
                    type: 'item',
                    label: t('Elevation profile'),
                    icon: TrendingUp,
                    onSelect: run(() => {
                        data.road.pick(road)
                        data.road.showProfile(true)
                    }),
                })
            }
            entries.push(
                { type: 'divider' },
                {
                    type: 'item',
                    label: t('Delete road'),
                    icon: Trash2,
                    shortcut: 'Del',
                    destructive: true,
                    disabled: data.road.pending,
                    onSelect: run(() => {
                        data.road.submit([{ kind: 'delete_selection', ids: [road.id] }])
                    }),
                },
            )
        }
    }

    // General viewport actions (always shown on empty canvas, or appended after divider for quick access)
    if (menu.target.kind === 'canvas') {
        if (mode === 'road' && data.road.state?.editable) {
            entries.push(
                {
                    type: 'item',
                    label: t('Draw road'),
                    icon: Spline,
                    shortcut: 'R',
                    onSelect: run(() => data.road.setTool('draw')),
                },
                {
                    type: 'item',
                    label: t('Roundabout'),
                    icon: CircleDot,
                    onSelect: run(() => data.road.setTool('ring')),
                },
                { type: 'divider' },
            )
        }
        const ui = useUI.getState()
        if (
            (mode === 'simulate' || mode === 'drive') &&
            ui.status === 'connected' &&
            ui.clock === 'realtime' &&
            writable
        ) {
            entries.push(
                {
                    type: 'item',
                    label: ui.paused ? t('Play') : t('Pause'),
                    icon: ui.paused ? Play : Pause,
                    onSelect: run(() => void data.client.setPaused(!ui.paused).catch(report)),
                },
                { type: 'divider' },
            )
        }
        if (mode === 'drive') {
            entries.push({
                type: 'item',
                label: t('Tactical map'),
                icon: Radar,
                active: drivePip,
                onSelect: run(() => usePreferences.setState({ drivePip: !drivePip })),
            })
        }
        entries.push(
            {
                type: 'item',
                label: t('Fit network'),
                icon: Maximize,
                onSelect: run(() => navigate('fit')),
            },
            {
                type: 'item',
                label: t('Reset north'),
                icon: Compass,
                onSelect: run(() => navigate('north')),
            },
            { type: 'divider' },
            {
                type: 'item',
                label: t('Map view'),
                icon: Map,
                active: projection === '2d',
                onSelect: run(() => setProjection('2d')),
            },
            {
                type: 'item',
                label: t('Street view'),
                icon: Layers,
                active: projection === '3d',
                onSelect: run(() => setProjection('3d')),
            },
            {
                type: 'item',
                label: t('Auto view'),
                icon: Route,
                active: projection === 'auto',
                onSelect: run(() => setProjection('auto')),
            },
            { type: 'divider' },
            {
                type: 'item',
                label: t('Command palette'),
                icon: Search,
                shortcut: 'Ctrl K',
                onSelect: run(() => useUI.setState({ palette: true })),
            },
            {
                type: 'item',
                label: t('Keyboard shortcuts'),
                icon: Keyboard,
                shortcut: '?',
                onSelect: run(() => useUI.setState({ shortcuts: true })),
            },
        )
    }

    return (
        <div
            ref={menuRef}
            role="menu"
            aria-label={t('Viewport context menu')}
            className="viewport-menu"
            style={{
                left: (pos?.left ?? menu.x) + 'px',
                top: (pos?.top ?? menu.y) + 'px',
                visibility: pos ? 'visible' : 'hidden',
            }}
            onContextMenu={(e) => e.preventDefault()}
        >
            <div className="viewport-menu-head">{heading}</div>
            {entries.map((entry, idx) =>
                entry.type === 'divider' ? (
                    <div key={`div-${idx}`} className="viewport-menu-sep" role="separator" />
                ) : (
                    <button
                        key={`${entry.label}-${idx}`}
                        type="button"
                        role="menuitem"
                        className={
                            'viewport-menu-item' +
                            (entry.destructive ? ' destructive' : '') +
                            (entry.active ? ' active' : '')
                        }
                        disabled={entry.disabled}
                        onClick={entry.onSelect}
                    >
                        <entry.icon className="size-3.5 shrink-0" />
                        <span className="truncate">{entry.label}</span>
                        {entry.shortcut && <kbd>{entry.shortcut}</kbd>}
                    </button>
                ),
            )}
        </div>
    )
}
