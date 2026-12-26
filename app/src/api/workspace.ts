import { demo } from '@/wasm/transport'
import type { QueryClient } from '@tanstack/react-query'
import type {
    NetworkView,
    ProjectInfo,
    ViewCommand,
    ViewportMessage,
    WorkspaceEvent,
} from '@/generated'
import { useUI } from '@/store/uiStore'
import {
    useCamera,
    changeView,
    lookAt,
    navigate,
    selectEntity,
    selectJunction,
} from '@/store/camera'
import { cameraReady, capture, rendered, settled, viewportState } from '@/store/viewport'
import { frameBuffer } from '@/store/frameBuffer'
import { usePreferences, useBackend } from '@/store/preferences'
import { preparingView, usePreparation, useLoading } from '@/store/loading'
import { changeLanguage } from '@/i18n'
import { chooseTheme } from '@/store/theme'
import { apiBase, getSession, roadState, projects } from './http'

async function changeCamera(command: Extract<ViewCommand, { type: 'Camera' }>) {
    const { preset, eye, target, focus_road, focus_entity, focus_junction } = command
    const { projectId } = useUI.getState()
    if (!projectId) throw Error('Open a project first')
    if (eye || target) {
        if (!eye || !target || Math.hypot(...eye.map((v, i) => v - target[i])) < 0.01)
            throw Error('Provide distinct eye and target coordinates')
        const xyz = ([x, y, z]: number[]) => ({ x, y, z })
        lookAt(xyz(eye), xyz(target))
        return
    }
    if (focus_entity != null) {
        const snapshot = frameBuffer.latest()?.snapshot
        if (
            !snapshot?.entities.some((e) => e.id === focus_entity) &&
            !snapshot?.hazards.some((h) => h.id === focus_entity)
        )
            throw Error('Unknown entity')
        selectEntity(focus_entity)
        if (!preset) navigate('focus')
    } else if (focus_road != null || focus_junction != null) {
        const state = await roadState(projectId)
        if (focus_road != null) {
            const road = state.roads.find((r) => r.id === focus_road)
            if (!road?.path.length) throw Error('Unknown road')
            const a = road.path[0],
                b = road.path[road.path.length - 1]
            navigate(
                'focus',
                road.path.length > 2
                    ? road.path[Math.floor(road.path.length / 2)]
                    : { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2, z: (a.z + b.z) / 2 },
                Math.min(180, Math.max(35, road.length)),
            )
        } else {
            const j =
                state.junctions.find((j) => j.id === focus_junction) ??
                state.junctions.find((j) => String(j.index) === focus_junction)
            if (!j) throw Error('Unknown junction')
            selectJunction(j.index)
            navigate('focus', j.center, 57)
        }
    }
    if (preset === 'fit' || preset === 'north') navigate(preset)
    if (preset === 'chase' || preset === 'hood') {
        if (!frameBuffer.latest()) throw Error('Open a session first')
        changeView(preset)
    }
    if (preset === 'free') changeView('perspective')
}
function ready(cache: QueryClient) {
    const { projectId, sessionId, mode, status } = useUI.getState()
    const running = sessionId && (mode === 'simulate' || mode === 'drive')
    if (running && status !== 'connected') return false
    if (!running && cache.isFetching({ queryKey: ['projects'] })) return false
    const revision = cache
        .getQueryData<ProjectInfo[]>(['projects'])
        ?.find((p) => p.project_id === projectId)?.revision
    return rendered(
        cache.getQueryData<NetworkView>(
            running ? ['session-view', sessionId] : ['network', projectId, revision],
        ),
    )
}
const frame = () => new Promise<void>((resolve) => requestAnimationFrame(() => resolve()))
async function waitFor(ok: () => boolean, signal: AbortSignal) {
    do {
        signal.throwIfAborted()
        await frame()
    } while (!ok())
}
async function execute(cache: QueryClient, c: ViewCommand, signal: AbortSignal) {
    const ui = useUI.getState()
    switch (c.type) {
        case 'GetState':
            return
        case 'OpenProject': {
            const list = await cache.fetchQuery({
                queryKey: ['projects'],
                queryFn: projects,
                staleTime: 0,
            })
            if (!list.some((p) => p.project_id === c.project_id)) throw Error('Unknown project')
            ui.disconnect()
            ui.project(c.project_id)
            ui.switchMode('road')
            break
        }
        case 'OpenSession': {
            if (c.mode && c.mode !== 'simulate' && c.mode !== 'drive')
                throw Error('Choose simulate or drive')
            const f = await getSession(c.session_id)
            if (ui.sessionId !== c.session_id) ui.join(c.session_id, f.project_id)
            ui.switchMode(c.mode ?? 'simulate')
            break
        }
        case 'SetMode':
            ui.switchMode(c.mode)
            break
        case 'SetProjection':
            useCamera.setState({
                projection: c.projection,
                view:
                    c.projection === '2d' && (c.ortho ?? usePreferences.getState().ortho)
                        ? 'ortho'
                        : 'perspective',
                target: null,
            })
            break
        case 'SetDisplay': {
            const { lighting, city, scenery, windows, model_quality, theme, language } = c
            usePreferences.setState((p) => ({
                lighting: lighting ?? p.lighting,
                city: city ?? p.city,
                scenery: scenery ?? p.scenery,
                windows: windows ?? p.windows,
                modelQuality: model_quality ?? p.modelQuality,
            }))
            if (theme) chooseTheme(theme)
            if (language) changeLanguage(language)
            break
        }
        case 'Camera':
            await changeCamera(c)
            break
        case 'Capture':
            if (!ui.projectId) throw Error('Open a project first')
            if (c.wait_ready !== false) {
                let stable = 0
                await waitFor(() => {
                    stable =
                        ready(cache) &&
                        !preparingView(usePreparation.getState()) &&
                        !useLoading.getState().owner &&
                        settled()
                            ? stable + 1
                            : 0
                    return stable >= 3
                }, signal)
            }
            return capture(signal)
    }
    if (useUI.getState().projectId) await waitFor(() => ready(cache), signal)
    await frame()
    await frame()
    if (c.type === 'Camera') {
        let prev = viewportState()
        await waitFor(() => {
            const state = viewportState()
            const done =
                ['chase', 'hood'].includes(useCamera.getState().view) ||
                [state.eye, state.target].every(
                    (p, i) =>
                        p &&
                        p.every(
                            (n, k) =>
                                Math.abs(n - ((i ? prev.target : prev.eye)?.[k] ?? Infinity)) <
                                0.005,
                        ),
                )
            prev = state
            return !!cameraReady() && done
        }, signal)
    }
}

export function connectWorkspace(cache: QueryClient) {
    if (demo) return
    let socket: WebSocket,
        timer: number | undefined,
        attempt = 0
    const lifetime = new AbortController()
    const send = (message: ViewportMessage) => {
        if (socket.readyState === WebSocket.OPEN) socket.send(JSON.stringify(message))
    }
    const focus = () =>
        send({ type: 'Focus', focused: document.hasFocus(), state: viewportState() })
    const invalidate = (...queryKey: unknown[]) => cache.invalidateQueries({ queryKey })
    function connect() {
        const url = new URL('workspace/ws', apiBase)
        url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:'
        const ws = (socket = new WebSocket(url))
        const connection = new AbortController()
        let client_id = ''
        let queue = Promise.resolve()
        ws.onmessage = ({ data }) => {
            const event: WorkspaceEvent = JSON.parse(data)
            switch (event.type) {
                case 'Connected':
                    client_id = event.client_id
                    attempt = 0
                    focus() // refresh across reconnects
                case 'Refresh':
                    for (const key of ['projects', 'sessions', 'road', 'network', 'traffic'])
                        void invalidate(key)
                    break
                case 'ProjectListChanged':
                    void invalidate('projects')
                    break
                case 'ProjectUpdated':
                    void invalidate('projects')
                    for (const key of ['network', 'road', 'traffic'])
                        void invalidate(key, event.project_id)
                    break
                case 'TrafficUpdated':
                    void invalidate('traffic', event.project_id)
                    break
                case 'SessionListChanged':
                    void invalidate('sessions')
                    break
                case 'View': {
                    const { request_id, command, timeout_ms } = event
                    const signal = AbortSignal.any([
                        connection.signal,
                        lifetime.signal,
                        AbortSignal.timeout(timeout_ms),
                    ])
                    queue = queue
                        .then(async () => {
                            signal.throwIfAborted()
                            const shot = await execute(cache, command, signal)
                            signal.throwIfAborted()
                            if (shot) {
                                const result = await fetch(
                                    new URL('workspace/captures/' + request_id, apiBase),
                                    {
                                        method: 'POST',
                                        body: shot.image,
                                        headers: {
                                            'Content-Type': 'image/png',
                                            'X-Movara-Client': client_id,
                                            'X-Movara-Viewport': JSON.stringify(shot.state),
                                        },
                                        signal,
                                    },
                                )
                                if (!result.ok) throw Error(await result.text())
                            } else send({ type: 'ViewAck', request_id, state: viewportState() })
                        })
                        .catch((e) => {
                            if (ws === socket)
                                send({ type: 'ViewError', request_id, message: String(e) })
                        })
                    break
                }
            }
        }
        ws.onclose = () => {
            connection.abort()
            if (!lifetime.signal.aborted)
                timer = window.setTimeout(connect, Math.min(500 * 2 ** attempt++, 8000))
        }
    }
    connect()
    const stops = [
        useUI.subscribe((s, o) => {
            if (s.mode !== o.mode || s.sessionId !== o.sessionId || s.projectId !== o.projectId)
                focus()
        }),
        useCamera.subscribe((s, o) => {
            if (s.view !== o.view || s.projection !== o.projection) focus()
        }),
        useBackend.subscribe(focus),
    ]
    for (const name of ['focus', 'blur', 'pointerdown'])
        window.addEventListener(name, focus, { signal: lifetime.signal })
    return () => {
        lifetime.abort()
        clearTimeout(timer)
        socket.close()
        stops.forEach((stop) => stop())
    }
}
