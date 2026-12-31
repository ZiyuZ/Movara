import { harborAvenue, linkedExample, samples, samplePath } from '@/lib/examples'
import { hasTourViews, tourVehicle, type ExampleTour } from '@/lib/exampleTour'
import { planTitle } from '@/i18n/planTitle'
import type { squareFiles } from '@/lib/streetFiles'
import { demo } from '@/wasm/transport'
import { notify, report } from '@/store/notices'
import { useProjectFiles } from './useProjectFiles'
import { useRoad } from '@/road/useRoad'
import { useTraffic } from '@/traffic/useTraffic'
import { demoPresets, usePreferences } from '@/store/preferences'
import { i18n } from '@/i18n'
import { preparingView, usePreparation } from '@/store/loading'
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { connectWorkspace } from '@/api/workspace'
import * as api from '@/api/http'
import { packagePreview, type PackageSummary } from '@/api/package'
import { keyboard } from '@/store/driving'
import { SessionClient } from '@/api/session'
import type { ClientRole, Mode, NetworkView } from '@/generated'
import { frameBuffer } from '@/store/frameBuffer'
import { recorder } from '@/store/recorder'
import { sessionLink, useUI } from '@/store/uiStore'
import { prepareRoute, type GuidedRun } from './driveGuide'
import { destination, namedIndex } from './projectDestination'

export { samples } from '@/lib/examples'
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
    const folders = useQuery({
        queryKey: ['local-projects'],
        queryFn: api.localProjects,
        enabled: !demo,
        refetchOnWindowFocus: true,
        staleTime: 0,
    })
    useEffect(() => connectWorkspace(cache), [cache])
    const ui = useUI()
    const { projectId, sessionId, role, mode, project, join, runId } = ui
    const preparing = usePreparation(preparingView)
    const file = useRef<HTMLInputElement>(null)
    const [pack, setPack] = useState<{ file: File; summary: PackageSummary }>()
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
    const runningMode = mode === 'simulate' || mode === 'drive'
    const canGuide = runningMode && role !== 'observer' && !!active?.has_drive_guides
    const traffic = useTraffic(
        active?.driving_lanes ? active.project_id : undefined,
        mode === 'traffic',
        active?.revision,
        canGuide,
    )
    const road = useRoad(active, mode === 'road')
    const files = useProjectFiles(active, road.pending || traffic.pending, traffic.dirty)
    const [leaveDraft, askToLeave] = useState<() => void>()
    function navigate(action: () => void) {
        if (traffic.dirty) askToLeave(() => action)
        else action()
    }
    const [launches] = useState(() => new Map<string, string>())
    const running = runningMode ? sessionId : undefined
    const network = useQuery({
        queryKey: running ? ['session-view', running] : ['network', projectId, active?.revision],
        initialData: () => {
            // An editor and a running session can share immutable geometry, but
            // an older session must never become the view of a newer revision.
            const frame = frameBuffer.latest()
            if (!active || !sessionId || frame?.session_id !== sessionId ||
                frame.project_id !== active.project_id || frame.revision !== active.revision)
                return undefined
            return cache.getQueryData<NetworkView>(
                running ? ['network', active.project_id, active.revision] : ['session-view', sessionId],
            )
        },
        queryFn: () => {
            if (running) return api.getSessionView(running)
            if (!projectId) throw new Error('No project selected')
            return api.getNetworkView(projectId)
        },
        enabled: !!active || !!running,
        staleTime: Infinity,
        structuralSharing: false,
    })
    const [initial] = useState(() => demo ? linkedExample(new URLSearchParams(location.search)) : undefined)
    const [loadedSamples] = useState(
        () =>
            new Map<string, string>(
                demo && projectId ? [[samplePath(initial ?? harborAvenue), projectId]] : [],
            ),
    )
    const example = projectId
        ? samples.find(item => loadedSamples.get(samplePath(item)) === projectId)
        : undefined
    const [packaged] = useState(() => new Set<string>())
    const load = useMutation({
        mutationFn: api.loadProject,
        onError(error, source) {
            if (!('part' in source)) report(error)
        },
        onSuccess(data, source) {
            if ('part' in source) {
                setPack(undefined)
                if (source.part !== 'static' && data.driving_lanes) {
                    packaged.add(data.project_id)
                    useUI.getState().switchMode('simulate')
                } else useUI.getState().switchMode('road')
            }
            if ('path' in source) loadedSamples.set(source.path, data.project_id)
            if ('blank' in source) useUI.getState().switchMode('road')
            project(data.project_id)
            void cache.invalidateQueries({ queryKey: ['projects'] })
        },
    })
    // Use only known sample names and server-listed directories. A URL
    // must never be forwarded as a file path. Keep older sample links working.
    const checkedSample = useRef(false)
    const [link, setLink] = useState<{ id: string; target: ReturnType<typeof destination> } | undefined>(
        () => initial && projectId ? { id: projectId, target: destination(new URLSearchParams(location.search)) } : undefined,
    )
    const target = link && link.id === projectId ? link.target : undefined
    const cameraIndex = target?.kind === 'view' ? namedIndex(active?.viewpoints, target.name) : -1
    const openingView = target?.kind === 'route'
        ? undefined
        : active?.viewpoints?.[Math.max(0, cameraIndex)]
    useEffect(() => {
        if (target?.kind === 'view' && active && cameraIndex < 0) {
            notify('warning', i18n.t('Viewpoint unavailable'))
            setLink(undefined)
        }
    }, [active, cameraIndex, target])
    const { mutate: openSample } = load
    useEffect(() => {
        if (checkedSample.current || demo) return
        const params = new URLSearchParams(location.search)
        const local = params.get('local')
        const requested = local ?? params.get('sample')
        if (sessionId || projectId || !requested) {
            checkedSample.current = true
            return
        }
        const sample = !local && linkedExample(params)
        if (!sample && folders.isPending) return
        checkedSample.current = true
        const path = sample
            ? samplePath(sample)
            : folders.data?.find((item) => item.key === requested)?.path
        if (path) {
            const target = destination(params)
            openSample({ path }, {
                onSuccess(data) {
                    if (!target) return
                    setLink({ id: data.project_id, target })
                },
            })
        } else if (local) notify('error', i18n.t('Local project unavailable'))
    }, [openSample, projectId, sessionId, folders.data, folders.isPending])
    const create = useMutation({
        onMutate(clock) {
            if (typeof clock === 'string') return
            return clock.label ?? (clock.plan_index != null ? traffic.state?.plans.plans[clock.plan_index]?.name : undefined)
        },
        mutationFn: (
            clock: Mode | {
                plan_index?: number
                dt?: number
                label?: string
                openDrawer?: boolean
                start_paused?: boolean
                wait_for_client?: boolean
            },
        ) => {
            if (!projectId) throw new Error('Open a project first')
            return api.createSession({
                project_id: projectId,
                ...(typeof clock === 'string'
                    ? { mode: clock, dt: usePreferences.getState().dt }
                    : {
                          mode: 'realtime',
                          plan_index: clock.plan_index,
                          start_paused: clock.start_paused,
                          wait_for_client: clock.wait_for_client,
                          dt: clock.dt ?? usePreferences.getState().dt,
                      }),
            })
        },
        onError: report,
        onSuccess(frame, clock, planName) {
            if (planName) launches.set(frame.session_id, planName)
            if (useUI.getState().projectId === frame.project_id) {
                // Geometry is immutable at a given project revision. Keep the mounted
                // street scene when switching between runs with the same geometry.
                const last = frameBuffer.latest()
                const same = last && last.project_id === frame.project_id &&
                    last.revision === frame.revision
                const view = (same && cache.getQueryData(['session-view', last.session_id])) ||
                    cache.getQueryData(['network', frame.project_id, frame.revision])
                if (view) cache.setQueryData(['session-view', frame.session_id], view)
                join(frame.session_id, frame.project_id)
                if (typeof clock !== 'string' && (!clock.wait_for_client || clock.plan_index != null)) {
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
    const [guide, setGuide] = useState<GuidedRun>()
    const [presentation, present] = useState<{
        tour: ExampleTour
        runId: string
        vehicle: number
    }>()
    const stopTour = useCallback(() => present(undefined), [])
    const tour = example?.tour
    const tourIndex = tour ? namedIndex(traffic.state?.plans.plans, tour.plan) : -1
    const playTour = useCallback(() => {
        if (!tour || !canGuide || tourIndex < 0 || !hasTourViews(tour, active?.viewpoints)) return false
        // Keep the viewer's previous run intact. The clock stays at zero until
        // the first 3D frame is ready, even on a cold network or a slow GPU.
        start(
            { plan_index: tourIndex, start_paused: true, wait_for_client: true, dt: 0.05 },
            {
                onSuccess(frame) {
                    if (useUI.getState().sessionId !== frame.session_id) return
                    const vehicle = tourVehicle(tour, frame.snapshot.entities)
                    if (vehicle == null) {
                        notify('warning', i18n.t('Tour interrupted'))
                        return
                    }
                    present({ tour, runId: frame.run_id, vehicle })
                },
            },
        )
        return true
    }, [tour, tourIndex, canGuide, active?.viewpoints, start])
    useEffect(() => {
        if (presentation && runId && presentation.runId !== runId) stopTour()
    }, [presentation, runId, stopTour])
    const startRoute = useCallback((plan_index: number) => {
        const plan = traffic.state?.plans.plans[plan_index]
        if (!canGuide || !plan?.guide) return
        const { name, guide } = plan
        start(
            { plan_index, label: name, start_paused: true, wait_for_client: true },
            {
                onSuccess(frame) {
                    const ui = useUI.getState()
                    if (
                        ui.sessionId !== frame.session_id ||
                        frame.ego_entity_id == null ||
                        frame.revision !== active?.revision ||
                        ui.role === 'observer'
                    ) return
                    const vehicle = frame.ego_entity_id
                    setGuide({ name, vehicle, runId: frame.run_id, route: prepareRoute(guide) })
                    ui.switchMode('drive')
                    useUI.setState({ inspector: false, selected: 'entity', entityId: vehicle })
                },
            },
        )
    }, [active?.revision, canGuide, start, traffic.state])
    useEffect(() => {
        if (
            (!demo && !active?.viewpoints?.length && !packaged.has(projectId ?? '') && !target) ||
            !projectId ||
            !active?.driving_lanes ||
            !runningMode ||
            (!packaged.has(projectId) && !Array.from(loadedSamples.values()).includes(projectId))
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
        if (target?.kind === 'tour' && tour) {
            if (canGuide && !traffic.state && !traffic.error) return
            setLink(undefined)
            if (playTour()) {
                opened.current = key
                return
            }
            notify('warning', i18n.t('Tour interrupted'))
        }
        if (target?.kind === 'route') {
            if (canGuide && !traffic.state && !traffic.error) return
            // Consume the link once, including invalid names. Later panel
            // changes should revisit the operator's current run.
            setLink(undefined)
            const plans = traffic.state?.plans.plans
            const index = namedIndex(plans, target.name)
            if (canGuide && plans?.[index]?.guide) {
                opened.current = key
                startRoute(index)
                return
            }
            notify('warning', i18n.t('Driving route unavailable'))
        }
        opened.current = key
        const last = lastVisited.get(key)
        const candidates = sessions.data.filter(
            (s) => s.project_id === projectId && s.revision === active.revision,
        )
        const existing = candidates.find((s) => s.session_id === last) ?? candidates[0]
        if (existing) join(existing.session_id, projectId)
        else start({ wait_for_client: true })
    }, [
        active,
        runningMode,
        projectId,
        sessionId,
        loadedSamples,
        packaged,
        lastVisited,
        sessions.data,
        starting,
        start,
        target,
        tour,
        playTour,
        canGuide,
        traffic.state,
        traffic.error,
        startRoute,
        join,
    ])

    function connect(id: string, nextRole: ClientRole = role) {
        if (id !== sessionId) join(id, sessions.data?.find((s) => s.session_id === id)?.project_id)
        else if (nextRole === role) retry((n) => n + 1)
        useUI.setState({ role: nextRole })
    }
    type Edition = keyof typeof squareFiles
    const [edition, setEdition] = useState<Edition>('compact')
    const [chooseScene, choose] = useState<{
        offerDrive: boolean
        choose: (choice: Edition, drive: boolean) => void
    }>()
    function sample(name: string, nextMode?: 'drive' | 'traffic' | 'road') {
        const example = samples.find((item) => item.file === name)
        if (!example) return
        const path = samplePath(example)
        function open(target = nextMode) {
            if (target) useUI.getState().switchMode(target)
            else if (example?.tour) useUI.getState().switchMode('simulate')
            openPath(path)
        }
        navigate(() => {
            if (!demo || name !== 'XinjiekouSquare') return open()
            choose({
                offerDrive: !nextMode && mode === 'simulate',
                choose(choice, drive) {
                    choose(undefined)
                    setEdition(choice)
                    usePreferences.setState(choice === 'full' ? demoPresets.high : demoPresets.performance)
                    open(drive ? 'drive' : nextMode)
                },
            })
        })
    }
    function openPath(path: string) {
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
        guide,
        startRoute,
        openingView,
        driving,
        file,
        launchName(id: string) {
            const name = launches.get(id)
            return name && planTitle(name)
        },
        files,
        navigate,
        leaveDraft,
        cancelLeave: () => askToLeave(undefined),
        newProject: () => navigate(() => load.mutate({ blank: { name: i18n.t('Untitled') } })),
        openLocal: (file: File) =>
            navigate(() => {
                if (!file.name.toLowerCase().endsWith('.zip')) return load.mutate(file)
                load.reset()
                void packagePreview(file)
                    .then((summary) => setPack({ file, summary }))
                    .catch(report)
            }),
        pack,
        closePackage: () => {
            if (!load.isPending) setPack(undefined)
        },
        sample,
        edition,
        example,
        playTour: tour && canGuide && tourIndex >= 0 ? playTour : undefined,
        presentation,
        stopTour,
        chooseScene,
        cancelScene: () => choose(undefined),
        folders: folders.data ?? [],
        openFolder: (item: api.LocalProject) => navigate(() => openPath(item.path)),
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
