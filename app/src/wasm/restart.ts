import { create } from 'zustand'
import type { QueryClient } from '@tanstack/react-query'
import * as api from '@/api/http'
import type { ProjectInfo } from '@/generated'
import { recorder } from '@/store/recorder'
import { useUI } from '@/store/uiStore'
import { navigate, setProjection } from '@/store/camera'

export type TourChapter = 0 | 1 | 2 | 3

export const useTourRequest = create(() => ({
    pass: 0,
    jumpToken: 0,
    startChapter: 0 as TourChapter,
}))
export function restartTour() {
    useTourRequest.setState(({ pass }) => ({ pass: pass + 1, startChapter: 0 }))
}
export function jumpToChapter(startChapter: TourChapter) {
    useTourRequest.setState(({ jumpToken }) => ({ jumpToken: jumpToken + 1, startChapter }))
}

export interface TourWorkspace {
    harbor?: string
    revision?: number
    session?: string
    workshop?: { id: string; revision: number; traffic: number; session?: string }
    conflict?: string
}

// Rewind the demo session in place. Never reload the page, discard imported
// projects or run the scripted trials against someone's edited street layout.
export async function rewind(cache: QueryClient, home: TourWorkspace, signal: AbortSignal) {
    const [projects, sessions] = await Promise.all([api.projects(), api.sessions()])
    signal.throwIfAborted()
    let original = projects.find((p) => p.project_id === home.harbor)
    const session = sessions.find((s) => s.session_id === home.session)
    const unchanged =
        original && original.revision === home.revision &&
        !(await api.getTrafficPlans(original.project_id)).version.traffic_revision
    signal.throwIfAborted()
    if (!original || !unchanged) {
        const copy = await api.loadProject({ path: 'assets/maps/HarborAvenue.movara.json' })
        if (signal.aborted) {
            await api.deleteProject(copy.project_id)
            signal.throwIfAborted()
        }
        cache.setQueryData<ProjectInfo[]>(['projects'], (list) => [...(list ?? projects), copy])
        original = copy
        home.harbor = copy.project_id
        home.revision = copy.revision
    }
    const frame =
        unchanged && session
            ? await api.resetSession(session.session_id, session.run_id)
            : await api.createSession({ project_id: original.project_id, mode: 'realtime', dt: 0.05 })
    home.session = frame.session_id
    signal.throwIfAborted()
    const ui = useUI.getState()
    recorder.live()
    ui.switchMode('simulate')
    if (ui.sessionId !== home.session) ui.join(home.session, home.harbor)
    useUI.setState({
        selected: 'session',
        junctionId: undefined,
        entityId: undefined,
        drawer: false,
        inspector: innerWidth > 760,
        outline: innerWidth > 760,
    })
    setProjection('2d')
    navigate('fit')

    // Recycle only the scratch intersection we created, never a visitor's edits.
    const old = home.workshop
    const project = projects.find((p) => p.project_id === old?.id)
    if (
        old &&
        project?.revision === old.revision &&
        !sessions.some((s) => s.project_id === old.id && s.session_id !== old.session)
    ) {
        if (
            !project.driving_lanes ||
            (await api.getTrafficPlans(old.id)).version.traffic_revision === old.traffic
        ) {
            signal.throwIfAborted()
            if (old.session && sessions.some((s) => s.session_id === old.session))
                await api.deleteSession(old.session)
            await api.deleteProject(old.id)
        }
    }
    if (home.workshop === old) home.workshop = undefined
    await Promise.all(
        ['projects', 'sessions'].map((key) => cache.invalidateQueries({ queryKey: [key] })),
    )
}
