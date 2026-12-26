import { demo } from '@/wasm/transport'
import { notify, report } from '@/store/notices'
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
import type { ClientRole, Mode, Source } from '@/generated'
import { frameBuffer } from '@/store/frameBuffer'
import { recorder } from '@/store/recorder'
import { sessionLink, useUI } from '@/store/uiStore'

export const samples = [
    { file: 'HarborAvenue', name: 'Harbor Avenue', subtitle: 'Urban grid' },
    { file: 'RoadLab', name: 'Road Lab', subtitle: 'Lane transitions' },
    { file: 'ConflictLab', name: 'Conflict Lab', subtitle: 'Safety experiments' },
    ...(demo
        ? []
        : [{ file: 'XinjiekouSquare', name: 'Xinjiekou Square', subtitle: 'Nanjing roundabout' }]),
]
export const roleName = {
    controller: 'Controller',
    observer: 'Observer',
    critical_driver: 'Critical driver',
}
const emptyFrame = () => undefined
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
    }, [cache])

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
        mutationFn: (clock: Mode | { plan_index?: number }) => {
            if (!projectId) throw new Error('Open a project first')
            return api.createSession({
                project_id: projectId,
                ...(typeof clock === 'string' ? { mode: clock } : { mode: 'realtime', ...clock }),
                dt: usePreferences.getState().dt,
            })
        },
        onError: report,
        onSuccess(frame, clock) {
            if (useUI.getState().projectId === frame.project_id) {
                // Reuse only a view compiled for the session's exact road revision.
                const view = cache.getQueryData(['network', frame.project_id, frame.revision])
                if (view) cache.setQueryData(['session-view', frame.session_id], view)
                join(frame.session_id, frame.project_id)
                if (typeof clock !== 'string') useUI.getState().switchMode('simulate')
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
        const existing = sessions.data.find(
            (s) => s.project_id === projectId && s.revision === active.revision,
        )
        if (existing) join(existing.session_id, projectId)
        else start('realtime')
    }, [
        active,
        runningMode,
        projectId,
        sessionId,
        loadedSamples,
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
    async function openLocal(input: File) {
        if (demo) {
            load.mutate(input)
            return
        }
        const text = await input.text()
        let source: Source
        if (input.name.toLowerCase().endsWith('.xodr')) source = { xodr: text }
        else if (input.name.toLowerCase().endsWith('.movara.json')) {
            const project = JSON.parse(text)
            if (!project || typeof project !== 'object' || Array.isArray(project))
                throw new Error('Expected a Movara project')
            source = { project }
        } else throw new Error('Choose a .movara.json or .xodr file')
        load.mutate(source)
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
        openLocal,
        sample,
        load,
        active,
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
