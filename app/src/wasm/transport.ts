import type { ImportStage } from '@/api/package'
import type { Frame, NetworkView, ProjectInfo } from '@/generated'

export const demo = import.meta.env.MODE === 'demo'
export type Startup = { project: ProjectInfo; frame: Frame; view: NetworkView }
export type Progress = { stage: 'download' | 'init' | 'map'; loaded: number; total: number }
export type Operation =
    | { kind: 'request'; path: string; method: string; body?: unknown }
    | { kind: 'connect'; id: string }
    | { kind: 'close'; id: string }

type Reply = { status: number } & (
    | { json: string; bytes?: never }
    | { bytes: Uint8Array<ArrayBuffer>; json?: never }
)

let worker: Worker
export function bind(engine: Worker) {
    worker = engine
}

function channel(op: Operation) {
    const { port1, port2 } = new MessageChannel()
    worker.postMessage(op, [port2])
    return port1
}

export function request(
    path: string,
    method: string,
    body?: unknown,
    signal?: AbortSignal,
    onStage?: (stage: ImportStage) => void,
) {
    return new Promise<Response>((resolve, reject) => {
        signal?.throwIfAborted()
        const port = channel({ kind: 'request', path, method, body })
        function abort() {
            port.close()
            reject(signal?.reason)
        }
        signal?.addEventListener('abort', abort, { once: true })
        port.onmessage = ({ data }: MessageEvent<Reply | { stage: ImportStage }>) => {
            if ('stage' in data) return onStage?.(data.stage)
            signal?.removeEventListener('abort', abort)
            port.close()
            resolve(
                new Response(data.bytes ?? data.json, {
                    status: data.status,
                    headers: data.bytes ? undefined : { 'Content-Type': 'application/json' },
                }),
            )
        }
    })
}

export function connect(id: string) {
    const port = channel({ kind: 'connect', id })
    return {
        readyState: WebSocket.OPEN,
        set onmessage(handler: (event: MessageEvent<string>) => void) {
            port.onmessage = handler
        },
        onclose: () => {},
        send: (request: string) => port.postMessage(request),
        close() {
            port.close()
            worker.postMessage({ kind: 'close', id } satisfies Operation)
        },
    }
}

// The worker owns archive bytes. Only the index crosses to the UI at import.
type Mount = { builtin: boolean; scene?: string; aerial?: string; vehicles: string[] }
export const packages = new Map<string, Mount>()
export function mount(id: string, keys: string[], target?: string) {
    const prefix = 'packages/' + id + '/'
    const scene = 'static/scene.glb'
    const aerial = 'static/scene.ortho.json'
    packages.set(id, {
        builtin: !!target && (packages.get(target)?.builtin ?? true),
        scene: keys.includes(scene) ? prefix + scene : undefined,
        aerial: keys.includes(aerial) ? prefix + aerial : undefined,
        vehicles: keys.filter((k) => k.startsWith('dynamic/vehicles/')).map((k) => prefix + k),
    })
}

export async function packageFile(path: string, signal: AbortSignal) {
    const response = await request(path, 'GET', undefined, signal)
    if (!response.ok) throw Error((await response.json()).error)
    return response
}
