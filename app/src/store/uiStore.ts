import { demo } from '@/wasm/transport'
import { usePreferences } from './preferences'
import { create } from 'zustand'
import type { ClientRole, EntityId, Frame, Mode } from '@/generated'

export const modes = ['road', 'traffic', 'simulate', 'drive'] as const
export const roles = [
    'controller',
    'observer',
    'critical_driver',
] as const satisfies readonly ClientRole[]
export type Workspace = (typeof modes)[number]
export type DockPanel = 'outline' | 'inspector' | 'drawer'
export type Panel = DockPanel | 'palette' | 'settings' | 'shortcuts'
export type PanelSizes = { left: number; right: number; bottom: number }
const query = new URLSearchParams(demo ? '' : location.search)

const LAYOUT_KEY = 'movara.layout'
export const defaultPanelSizes: PanelSizes = { left: 218, right: 286, bottom: 155 }
const sizeBounds: Record<keyof PanelSizes, [number, number]> = {
    left: [170, 420],
    right: [220, 460],
    bottom: [136, 420],
}

type Layout = Partial<Record<DockPanel, boolean>>
type StoredLayout = {
    version: 1
    layouts: Partial<Record<Workspace, Layout>>
    sizes: PanelSizes
}

function clampSize(side: keyof PanelSizes, value: unknown): number {
    const [min, max] = sizeBounds[side]
    if (typeof value !== 'number' || !Number.isFinite(value)) return defaultPanelSizes[side]
    return Math.round(Math.min(max, Math.max(min, value)))
}

function loadLayout(): StoredLayout {
    const fallback: StoredLayout = { version: 1, layouts: {}, sizes: { ...defaultPanelSizes } }
    try {
        const raw = localStorage.getItem(LAYOUT_KEY)
        if (!raw) return fallback
        const parsed = JSON.parse(raw) as Partial<StoredLayout>
        if (!parsed || typeof parsed !== 'object') return fallback
        const layouts: Partial<Record<Workspace, Layout>> = {}
        if (parsed.layouts && typeof parsed.layouts === 'object') {
            for (const mode of modes) {
                const entry = parsed.layouts[mode]
                if (!entry || typeof entry !== 'object') continue
                const clean: Layout = {}
                if (typeof entry.outline === 'boolean') clean.outline = entry.outline
                if (typeof entry.inspector === 'boolean') clean.inspector = entry.inspector
                if (typeof entry.drawer === 'boolean') clean.drawer = entry.drawer
                if (Object.keys(clean).length) layouts[mode] = clean
            }
        }
        const sizes: PanelSizes = {
            left: clampSize('left', parsed.sizes?.left),
            right: clampSize('right', parsed.sizes?.right),
            bottom: clampSize('bottom', parsed.sizes?.bottom),
        }
        return { version: 1, layouts, sizes }
    } catch {
        return fallback
    }
}

let saveTimer: number | undefined
function persistLayout(layouts: Partial<Record<Workspace, Layout>>, sizes: PanelSizes, immediate = false) {
    const write = () => {
        saveTimer = undefined
        try {
            localStorage.setItem(
                LAYOUT_KEY,
                JSON.stringify({ version: 1, layouts, sizes } satisfies StoredLayout),
            )
        } catch {
            // Ignore storage quota / private mode failures.
        }
    }
    window.clearTimeout(saveTimer)
    if (immediate) write()
    else saveTimer = window.setTimeout(write, 180)
}

function defaultDock(mode: Workspace, layouts: Partial<Record<Workspace, Layout>>) {
    const wide = window.innerWidth > 760
    const saved = layouts[mode]
    return {
        outline: wide ? (saved?.outline ?? mode !== 'drive') : false,
        inspector: wide ? (saved?.inspector ?? true) : false,
        drawer: mode === 'simulate' ? (saved?.drawer ?? false) : false,
    }
}

const initialLayout = loadLayout()
const initialMode: Workspace = modes.find((v) => v === query.get('mode')) ?? 'simulate'

interface UI {
    layouts: Partial<Record<Workspace, Layout>>
    panelSizes: PanelSizes
    layoutVersion: number
    mode: Workspace
    role: ClientRole
    selected: 'project' | 'session' | 'entity' | 'junction'
    entityId?: EntityId
    junctionId?: number
    tool: 'select' | 'pan'
    outline: boolean
    inspector: boolean
    drawer: boolean
    palette: boolean
    settings: boolean
    shortcuts: boolean
    trafficDraft: boolean
    projectId?: string
    sessionId?: string
    runId?: string
    clock?: Mode
    egoEntityId?: EntityId | null
    reviewing: boolean
    paused: boolean
    waitingForView: boolean
    faulted: boolean
    status: 'idle' | 'connecting' | 'connected' | 'reconnecting' | 'disconnected'
    switchMode: (mode: Workspace) => void
    toggle: (key: Panel) => void
    setPanelSize: (side: keyof PanelSizes, px: number) => void
    resetLayout: () => void
    project: (id: string) => void
    disconnect: () => void
    join: (id: string, projectId?: string) => void
    sync: (frame: Frame) => void
}

const detached = {
    runId: undefined,
    clock: undefined,
    paused: true,
    waitingForView: false,
    faulted: false,
    egoEntityId: undefined,
    entityId: undefined,
    junctionId: undefined,
}
const initialSession = query.get('session') || undefined
export function nextCar(frame: Frame, current?: number) {
    const cars = frame.snapshot.entities.filter(
        (e) => e.kind.endsWith('Vehicle') && e.motion_status === 'Active' && e.id !== current,
    )
    const moving = cars.filter((e) => e.speed > 1)
    const choices = moving.length ? moving : cars
    return choices.find((e) => e.id > (current ?? 0)) ?? choices[0]
}

export const useUI = create<UI>((set, get) => ({
    ...detached,
    layouts: initialLayout.layouts,
    panelSizes: initialLayout.sizes,
    layoutVersion: 0,
    reviewing: false,
    sessionId: initialSession,
    role: demo
        ? 'controller'
        : (roles.find((v) => v === query.get('role')) ?? usePreferences.getState().role),
    mode: initialMode,
    status: initialSession ? 'connecting' : 'idle',
    selected: initialSession ? 'session' : 'project',
    tool: 'select',
    ...defaultDock(initialMode, initialLayout.layouts),
    palette: false,
    settings: false,
    shortcuts: false,
    trafficDraft: false,
    switchMode: (mode) =>
        set((s) =>
            mode === s.mode
                ? s
                : {
                      mode,
                      ...defaultDock(mode, s.layouts),
                      entityId: mode === 'drive' || mode === 'simulate' ? s.entityId : undefined,
                      junctionId: undefined,
                      selected:
                          (mode === 'drive' || mode === 'simulate') && s.entityId != null
                              ? 'entity'
                              : mode === 'simulate' && s.sessionId
                                ? 'session'
                                : 'project',
                  },
        ),
    toggle: (key) => {
        const { mode, layouts, panelSizes } = get()
        const value = !get()[key]
        if (key === 'palette' || key === 'settings' || key === 'shortcuts')
            return set({ [key]: value })
        // Remember explicit toggles only. Automatic reveals and guided tours
        // must not overwrite the user's layout in other modes.
        const nextLayouts = { ...layouts, [mode]: { ...layouts[mode], [key]: value } }
        persistLayout(nextLayouts, panelSizes, true)
        set({
            [key]: value,
            layouts: nextLayouts,
        })
    },
    setPanelSize: (side, px) => {
        const { layouts, panelSizes } = get()
        const next = clampSize(side, px)
        if (next === panelSizes[side]) return
        const sizes = { ...panelSizes, [side]: next }
        persistLayout(layouts, sizes)
        set({ panelSizes: sizes })
    },
    resetLayout: () => {
        const { mode, layoutVersion } = get()
        window.clearTimeout(saveTimer)
        saveTimer = undefined
        try {
            localStorage.removeItem(LAYOUT_KEY)
        } catch {
            // Ignore storage failures.
        }
        const sizes = { ...defaultPanelSizes }
        set({
            layouts: {},
            panelSizes: sizes,
            layoutVersion: layoutVersion + 1,
            ...defaultDock(mode, {}),
        })
    },
    project: (projectId) => {
        if (projectId === get().projectId)
            set({ selected: 'project', entityId: undefined, junctionId: undefined })
        else
            set({
                ...detached,
                projectId,
                sessionId: undefined,
                status: 'idle',
                selected: 'project',
            })
    },
    disconnect: () =>
        set({ ...detached, sessionId: undefined, status: 'idle', selected: 'project' }),
    join: (sessionId, projectId) =>
        set({ ...detached, sessionId, projectId, status: 'connecting', selected: 'session' }),
    sync: (frame) => {
        const prev = get()
        if (prev.sessionId !== frame.session_id) return
        const { run_id: runId, ego_entity_id: egoEntityId, paused, faulted } = frame
        // Keep a chosen car through stops. Only switch the camera when it leaves.
        const lost =
            demo &&
            prev.mode === 'drive' &&
            !prev.reviewing &&
            (prev.entityId != null
                ? !frame.snapshot.entities.some((e) => e.id === prev.entityId)
                : prev.egoEntityId != null && prev.egoEntityId !== egoEntityId)
        const follow =
            lost &&
            prev.runId === runId &&
            frame.snapshot.entities.find((e) => e.id === egoEntityId)?.control_mode !==
                'ExternalControl'
        if (
            !follow &&
            prev.status === 'connected' &&
            prev.runId === runId &&
            prev.egoEntityId === egoEntityId &&
            prev.paused === paused &&
            prev.waitingForView === frame.waiting_for_view &&
            prev.faulted === faulted
        )
            return
        set({
            runId,
            egoEntityId,
            paused,
            waitingForView: frame.waiting_for_view,
            faulted,
            projectId: frame.project_id,
            clock: frame.mode,
            status: 'connected',
            ...(follow ? { entityId: nextCar(frame)?.id, selected: 'entity' as const } : {}),
            ...(runId !== prev.runId
                ? { entityId: undefined, junctionId: undefined, selected: 'session' as const }
                : {}),
        })
    },
}))
export function sessionLink(sessionId: string, role: ClientRole, mode: Workspace) {
    const url = new URL(location.href)
    url.search = new URLSearchParams({ session: sessionId, mode, role }).toString()
    return url.href
}
