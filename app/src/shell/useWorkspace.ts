import { demo } from '@/wasm/transport'
import { notify, report } from '@/store/notices'
import { useProjectFiles } from './useProjectFiles'
import { useRoad } from '@/road/useRoad'
import { useTraffic } from '@/traffic/useTraffic'
import { usePreferences } from '@/store/preferences'
import { i18n } from '@/i18n'
import { preparingView, usePreparation } from '@/store/loading'
import { useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { connectWorkspace } from '@/api/workspace'
import * as api from '@/api/http'
import { keyboard } from '@/store/driving'
import { SessionClient } from '@/api/session'
import type { ClientRole, Mode } from '@/generated'
import { frameBuffer } from '@/store/frameBuffer'
import { recorder } from '@/store/recorder'
import { sessionLink, useUI } from '@/store/uiStore'

export const samples = [
    { file: 'HarborAvenue', name: 'Harbor Avenue', subtitle: 'Urban grid' },
    { file: 'RoadLab', name: 'Road Lab', subtitle: 'Lane transitions' },
    { file: 'ConflictLab', name: 'Conflict Lab', subtitle: 'Safety experiments' },
    { file: 'XinjiekouSquare', name: 'Xinjiekou Square', subtitle: 'Nanjing roundabout' },
]
export const roleName = {
    controller: 'Controller',
    observer: 'Observer',
    critical_driver: 'Critical driver',
}
const emptyFrame = () => undefined
export function recordingRange() {
    const { first, last } = recorder.state()
    const start = recorder.at(first)
    const end = recorder.at(last)
    if (!start || !end) return ''
    return i18n.t('Recording range', {
        from: start.sim_time.toFixed(2),
        to: end.sim_time.toFixed(2),
        count: last - first + 1,
    })
}

export function useFrameInfo(active = true) {
    return useSyncExternalStore(frameBuffer.subscribe, active ? frameBuffer.read : emptyFrame)
}
export function useWorkspace() {
    const cache = useQueryClient()
    useEffect(() => connectWorkspace(cache), [cache])
    const ui = useUI()
    const { projectId, sessionId, role, mode, project, join, runId } = ui
    const preparing = usePreparation(preparingView)
    const file = useRef<HTMLInputElement>(null)
    const [attempt, retry] = useState(0)
    const [lastVisited] = useState(() => new Map<string, string>())
    const { client, driving } = useMemo(() => {
        const client = new SessionClient({
            frame(message) {
                const previous = useUI.getState()
                if (
                    previous.status === 'reconnecting' &&
                    previous.runId &&
                    message.run_id !== previous.runId
                ) {
                    notify('info', i18n.t('Reconnected to a new run'))
                    void cache.invalidateQueries({ queryKey: ['session-view', message.session_id] })
                    void cache.invalidateQueries({ queryKey: ['projects'] })
                }
                if (
                    demo &&
                    previous.sessionId === message.session_id &&
                    previous.runId !== message.run_id
                )
                    lastVisited.set(message.project_id + ':' + message.revision, message.session_id)
                previous.sync(message)
                frameBuffer.push(message)
                driving.sync(message)
                if (message.type === 'Reset')
                    void cache.invalidateQueries({ queryKey: ['sessions'] })
            },
            error: report,
            closed(retrying) {
                if (!retrying) notify('error', i18n.t('Session disconnected'))
                useUI.setState({ status: retrying ? 'reconnecting' : 'disconnected' })
                void cache.invalidateQueries({ queryKey: ['sessions'] })
            },
        })
        const driving = keyboard(client)
        return { client, driving }
    }, [cache, lastVisited])

    useEffect(() => {
        if (!sessionId) return
        useUI.setState({ status: 'connecting' })
        client.connect(sessionId, role)
        const detach = driving.attach()
        return () => {
            detach()
            client.close()
            frameBuffer.clear()
        }
    }, [client, driving, sessionId, role, attempt])

    // Only the standalone demo owns its clock during instant replay.
    const hold =
        ((preparing && !ui.reviewing) || (demo && ui.reviewing && recorder.inClip())) &&
        (mode === 'drive' || mode === 'simulate') &&
        ui.status === 'connected' &&
        ui.clock === 'realtime' &&
        role !== 'observer' &&
        !ui.faulted
    useLayoutEffect(() => {
        if (!hold || !runId) return
        void client.setViewLoading(runId, true)
        return () => void client.setViewLoading(runId, false)
    }, [client, hold, runId])

    useEffect(() => {
        if (demo) return
        const url = new URL(location.href)
        if (sessionId) history.replaceState(null, '', sessionLink(sessionId, role, mode))
        else if (url.searchParams.has('session')) {
            url.searchParams.delete('session')
            history.replaceState(null, '', url)
        }
    }, [mode, role, sessionId])

    const health = useQuery({ queryKey: ['health'], queryFn: api.health, refetchInterval: 8000 })
    const projects = useQuery({
        queryKey: ['projects'],
        queryFn: api.projects,
        refetchInterval: 8000,
    })
    const sessions = useQuery({
        queryKey: ['sessions'],
        queryFn: api.sessions,
        refetchInterval: 5000,
    })
    const active = projects.data?.find((p) => p.project_id === projectId)
    const traffic = useTraffic(
        active?.driving_lanes ? active.project_id : undefined,
        mode === 'traffic',
        active?.revision,
    )
    const road = useRoad(active, mode === 'road')
    const files = useProjectFiles(active, road.pending || traffic.pending, traffic.dirty)
    const [leaveDraft, askToLeave] = useState<() => void>()
    function navigate(action: () => void) {
        if (traffic.dirty) askToLeave(() => action)
        else action()
    }
    const [launches] = useState(() => new Map<string, string>())
    const runningMode = mode === 'simulate' || mode === 'drive'
    const running = runningMode ? sessionId : undefined
    const network = useQuery({
        queryKey: running ? ['session-view', running] : ['network', projectId, active?.revision],
        queryFn: () => {
            if (running) return api.getSessionView(running)
            if (!projectId) throw new Error('No project selected')
            return api.getNetworkView(projectId)
        },
        enabled: !!active || !!running,
        staleTime: Infinity,
        structuralSharing: false,
    })
    const [loadedSamples] = useState(
        () =>
            new Map<string, string>(
                demo && projectId ? [['assets/maps/HarborAvenue.movara.json', projectId]] : [],
            ),
    )
    const load = useMutation({
        mutationFn: api.loadProject,
        onError: report,
        onSuccess(data, source) {
            if ('path' in source) loadedSamples.set(source.path, data.project_id)
            if ('blank' in source) useUI.getState().switchMode('road')
            project(data.project_id)
            void cache.invalidateQueries({ queryKey: ['projects'] })
        },
    })
    const create = useMutation({
        onMutate(clock) {
            if (typeof clock === 'string') return
            return clock.label ?? (clock.plan_index != null ? traffic.state?.plans.plans[clock.plan_index]?.name : undefined)
        },
        mutationFn: (
            clock: Mode | { plan_index?: number; dt?: number; label?: string; openDrawer?: boolean },
        ) => {
            if (!projectId) throw new Error('Open a project first')
            return api.createSession({
                project_id: projectId,
                ...(typeof clock === 'string'
                    ? { mode: clock, dt: usePreferences.getState().dt }
                    : {
                          mode: 'realtime',
                          plan_index: clock.plan_index,
                          dt: clock.dt ?? usePreferences.getState().dt,
                      }),
            })
        },
        onError: report,
        onSuccess(frame, clock, planName) {
            if (planName) launches.set(frame.session_id, planName)
            if (useUI.getState().projectId === frame.project_id) {
                // A live server may have published another revision during session creation.
                if (demo) {
                    const view = cache.getQueryData(['network', frame.project_id, frame.revision])
                    if (view) cache.setQueryData(['session-view', frame.session_id], view)
                }
                join(frame.session_id, frame.project_id)
                if (typeof clock !== 'string') {
                    useUI.getState().switchMode('simulate')
                    if (clock.openDrawer) useUI.setState({ drawer: true })
                }
            }
            void cache.invalidateQueries({ queryKey: ['sessions'] })
        },
    })
    // Demonstration maps open directly into traffic. Revisit the same run when possible.
    const opened = useRef<string | undefined>(undefined)
    const { isPending: starting, mutate: start } = create
    useEffect(() => {
        if (
            !demo ||
            !projectId ||
            !active?.driving_lanes ||
            !runningMode ||
            !Array.from(loadedSamples.values()).includes(projectId)
        ) {
            opened.current = undefined
            return
        }
        const key = projectId + ':' + active.revision
        if (sessionId || opened.current === key) {
            opened.current = key
            return
        }
        if (!sessions.data || starting) return
        opened.current = key
        const last = lastVisited.get(key)
        const candidates = sessions.data.filter(
            (s) => s.project_id === projectId && s.revision === active.revision,
        )
        const existing = candidates.find((s) => s.session_id === last) ?? candidates[0]
        if (existing) join(existing.session_id, projectId)
        else start('realtime')
    }, [
        active,
        runningMode,
        projectId,
        sessionId,
        loadedSamples,
        lastVisited,
        sessions.data,
        starting,
        start,
        join,
    ])

    function connect(id: string, nextRole: ClientRole = role) {
        if (id !== sessionId) join(id, sessions.data?.find((s) => s.session_id === id)?.project_id)
        else if (nextRole === role) retry((n) => n + 1)
        useUI.setState({ role: nextRole })
    }
    function sample(name: string) {
        const path = `assets/maps/${name}.movara.json`
        const id = loadedSamples.get(path)
        if (id && projects.data?.some((p) => p.project_id === id)) project(id)
        else load.mutate({ path })
    }
    async function copyLink() {
        if (!sessionId) return
        if (!navigator.clipboard) throw new Error('Clipboard requires localhost or HTTPS')
        await navigator.clipboard.writeText(sessionLink(sessionId, 'controller', 'drive'))
        notify('success', i18n.t('Driving link copied'))
    }
    return {
        client,
        driving,
        file,
        launches,
        files,
        navigate,
        leaveDraft,
        cancelLeave: () => askToLeave(undefined),
        newProject: () => navigate(() => load.mutate({ blank: { name: i18n.t('Untitled') } })),
        openLocal: (file: File) => navigate(() => load.mutate(file)),
        sample: (name: string) => navigate(() => sample(name)),
        load,
        active,
        welcome: !projectId && !sessionId && !sessions.data?.length,
        empty:
            !!active &&
            !active.driving_lanes &&
            mode !== 'road' &&
            (mode === 'traffic' || !sessionId),
        projects: projects.data ?? [],
        sessions: sessions.data ?? [],
        network,
        traffic,
        road,
        health,
        create,
        connect,
        copyLink,
    }
}
export type WorkspaceData = ReturnType<typeof useWorkspace>
