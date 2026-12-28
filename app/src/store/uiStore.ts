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
export type Panel = 'outline' | 'inspector' | 'drawer' | 'palette' | 'settings'
const query = new URLSearchParams(demo ? '' : location.search)

type Layout = Partial<Record<Exclude<Panel, 'palette'>, boolean>>
interface UI {
    layouts: Partial<Record<Workspace, Layout>>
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
    layouts: {},
    reviewing: false,
    sessionId: initialSession,
    role: demo
        ? 'controller'
        : (roles.find((v) => v === query.get('role')) ?? usePreferences.getState().role),
    mode: modes.find((v) => v === query.get('mode')) ?? 'simulate',
    status: initialSession ? 'connecting' : 'idle',
    selected: initialSession ? 'session' : 'project',
    tool: 'select',
    outline: query.get('mode') !== 'drive' && window.innerWidth > 760,
    inspector: window.innerWidth > 760,
    drawer: false,
    palette: false,
    settings: false,
    trafficDraft: false,
    switchMode: (mode) =>
        set((s) =>
            mode === s.mode
                ? s
                : {
                      mode,
                      outline: mode !== 'drive' && window.innerWidth > 760,
                      inspector: window.innerWidth > 760,
                      drawer: false,
                      ...s.layouts[mode],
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
        const { mode, layouts } = get()
        const value = !get()[key]
        if (key === 'palette' || key === 'settings') return set({ [key]: value })
        // Remember explicit toggles only. Automatic reveals and guided tours
        // must not overwrite the user's layout in other modes.
        set({
            [key]: value,
            layouts: { ...layouts, [mode]: { ...layouts[mode], [key]: value } },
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
