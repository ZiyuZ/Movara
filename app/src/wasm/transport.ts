import type { Frame, NetworkView, ProjectInfo } from '@/generated'

export const demo = import.meta.env.MODE === 'demo'
export type Startup = { project: ProjectInfo; frame: Frame; view: NetworkView }
export type Progress = { stage: 'download' | 'init' | 'map'; loaded: number; total: number }
export type Operation =
    | { kind: 'request'; path: string; method: string; body?: unknown }
    | { kind: 'connect'; id: string }
    | { kind: 'close'; id: string }

let worker: Worker
export function bind(engine: Worker) {
    worker = engine
}

function channel(op: Operation) {
    const { port1, port2 } = new MessageChannel()
    worker.postMessage(op, [port2])
    return port1
}

export function request(path: string, method: string, body?: unknown, signal?: AbortSignal) {
    return new Promise<Response>((resolve, reject) => {
        signal?.throwIfAborted()
        const port = channel({ kind: 'request', path, method, body })
        function abort() {
            port.close()
            reject(signal?.reason)
        }
        signal?.addEventListener('abort', abort, { once: true })
        port.onmessage = ({ data }: MessageEvent<{ json: string; status: number }>) => {
            signal?.removeEventListener('abort', abort)
            port.close()
            resolve(
                new Response(data.json, {
                    status: data.status,
                    headers: { 'Content-Type': 'application/json' },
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
