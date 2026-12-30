import type { ImportStage, PackageChoice } from '@/api/package'
import type { Operation, Progress, Startup } from './transport'
import { fileBody, projectBody } from '@/api/projectFile'
import type { Frame, ProjectInfo, Request } from '@/generated'

const base = new URL(import.meta.env.BASE_URL, self.location.origin)
const size = Number(import.meta.env.VITE_WASM_SIZE)
const engineURL = (name: string) => new URL('engine/movara_wasm' + name + '?v=' + size, base).href
interface Engine {
    import_package(bytes: Uint8Array, options: string, progress: (stage: ImportStage) => void): string
    asset(id: string, key: string): Uint8Array<ArrayBuffer>
    realtime_dt(id: string): number
    request(method: string, path: string, json: string): string
}
let engine: Engine

async function download() {
    const response = await fetch(engineURL('_bg.wasm'))
    if (!response.ok || !response.body) throw new Error('WASM HTTP ' + response.status)
    const reader = response.body.getReader()
    // Fetch exposes decoded bytes. Content-Length can count the compressed payload.
    const total =
        size ||
        (!response.headers.has('content-encoding')
            ? Number(response.headers.get('content-length'))
            : 0)
    const chunks: Uint8Array<ArrayBuffer>[] = []
    let lastPercent = -1
    let loaded = 0
    for (;;) {
        const { done, value } = await reader.read()
        if (done) break
        chunks.push(value)
        loaded += value.byteLength
        const percent = total ? Math.floor((loaded * 100) / total) : Math.floor(loaded / 65536)
        if (percent !== lastPercent) {
            postMessage({ stage: 'download', loaded, total } satisfies Progress)
            lastPercent = percent
        }
    }
    return new Blob(chunks).arrayBuffer()
}

async function sample(path: string) {
    if (
        !/^assets\/maps\/(HarborAvenue|ConflictLab|RoadLab|XinjiekouSquare)\.movara\.json$/.test(
            path,
        )
    )
        throw new Error('Unknown example')
    const response = await fetch(new URL(path.slice('assets/'.length), base))
    if (!response.ok) throw new Error('Map HTTP ' + response.status)
    return response.text()
}

function call(path: string, method = 'GET', input?: unknown) {
    return engine.request(method, path, JSON.stringify(input ?? null))
}

// Preserve integer IDs exactly and keep local file parsing off the UI thread.
async function loadProject(body: unknown) {
    if (body instanceof File) return engine.request('POST', 'projects', await fileBody(body))
    if (body && typeof body === 'object' && 'path' in body)
        return engine.request('POST', 'projects', projectBody(await sample(String(body.path))))
    return call('projects', 'POST', body)
}

async function start() {
    const [bytes, bindings] = await Promise.all([
        download(),
        import(/* @vite-ignore */ engineURL('.js')),
    ])
    postMessage({
        stage: 'init',
        loaded: bytes.byteLength,
        total: bytes.byteLength,
    } satisfies Progress)
    await bindings.default({ module_or_path: bytes })
    engine = new bindings.Engine()
    postMessage({
        stage: 'map',
        loaded: bytes.byteLength,
        total: bytes.byteLength,
    } satisfies Progress)
    const project: ProjectInfo = JSON.parse(
        await loadProject({ path: 'assets/maps/HarborAvenue.movara.json' }),
    )
    const frame: Frame = JSON.parse(
        call('sessions', 'POST', { project_id: project.project_id, mode: 'realtime', dt: 0.05 }),
    )
    const view = JSON.parse(call('projects/' + project.project_id + '/network-view'))
    postMessage({ project, frame, view } satisfies Startup)
}

// Only the attached session owns a clock. Switching tabs within the workbench
// never queues missed wall time or keeps inactive worlds running in the background.
let live: ReturnType<typeof attach> | undefined
function attach(id: string, port: MessagePort) {
    const path = 'sessions/' + id + '/'
    let timer: ReturnType<typeof setTimeout> | undefined
    let deadline = performance.now()
    function send(json: string) {
        port.postMessage(json)
        const dt = engine.realtime_dt(id)
        if (!dt) {
            clearTimeout(timer)
            deadline = 0
            timer = undefined
        } else if (!timer) {
            const now = performance.now()
            deadline = (deadline || now) + dt * 1000
            if (deadline < now) deadline = now
            timer = setTimeout(() => {
                timer = undefined
                send(call(path + 'tick', 'POST'))
            }, deadline - now)
        }
    }
    function submit(json: string) {
        try {
            send(engine.request('POST', path + 'message', json))
        } catch (e) {
            const { request_id }: Request = JSON.parse(json)
            port.postMessage(JSON.stringify({ type: 'Error', request_id, message: reason(e) }))
        }
    }
    port.onmessage = ({ data }) => submit(data)
    submit('{"type":"GetSnapshot"}')
    return {
        id,
        send,
        close() {
            clearTimeout(timer)
            port.close()
            call(path + 'detach', 'POST')
        },
    }
}

function reason(e: unknown) {
    return e instanceof Error ? e.message : String(e)
}

self.onmessage = async ({ data, ports: [port] }: MessageEvent<Operation>) => {
    if (data.kind === 'connect') {
        live?.close()
        live = attach(data.id, port)
        return
    }
    if (data.kind === 'close') {
        if (live?.id === data.id) {
            live.close()
            live = undefined
        }
        return
    }
    try {
        const [path, query] = data.path.split('?')
        if (path === 'projects/import/package') {
            const { file, part, target } = data.body as PackageChoice
            const options = { part, target: target?.project_id, revision: target?.revision }
            const json = engine.import_package(
                new Uint8Array(await file.arrayBuffer()),
                JSON.stringify(options),
                (stage) => port.postMessage({ stage }),
            )
            port.postMessage({ status: 200, json })
            return
        }
        if (path.startsWith('packages/')) {
            const [, id, ...key] = path.split('/')
            const bytes = engine.asset(id, key.join('/'))
            port.postMessage({ status: 200, bytes }, [bytes.buffer])
            return
        }
        let body = data.body
        if (query)
            body = Object.fromEntries(
                [...new URLSearchParams(query)].map(([k, v]) => [k, Number(v)]),
            )
        if (data.method === 'DELETE' && live && path === 'sessions/' + live.id) {
            live.close()
            live = undefined
        }
        const json =
            path === 'projects' && data.method === 'POST'
                ? await loadProject(body)
                : call(path, data.method, body)
        if (live && path === 'sessions/' + live.id + '/reset')
            live.send(JSON.stringify({ type: 'Reset', ...JSON.parse(json) }))
        port.postMessage({ status: 200, json })
    } catch (e) {
        const error = reason(e)
        port.postMessage({
            status: error.includes('Refresh before editing') ? 409 : 400,
            json: JSON.stringify({ error }),
        })
    } finally {
        port.close()
    }
}

start().catch((e) => postMessage({ error: reason(e) }))
