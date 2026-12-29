import { v4 as uuid } from 'uuid'
import type { ClientMessage, ClientRole, Command, Request, ServerMessage } from '@/generated'
import * as local from '@/wasm/transport'
import { apiBase } from './http'

const viewport = 'movara.viewport.v1'
const latest = 'movara.viewport.latest.v1'

type Update = Exclude<ServerMessage, { type: 'Error' }>
type Pending = {
    resolve: (message: Update) => void
    reject: (error: Error) => void
    timer: number
}

// One socket per window. Never queue writes for a future connection or run.
export class SessionClient {
    private socket?: WebSocket | ReturnType<typeof local.connect>
    private run?: string
    private retry?: number
    private pending = new Map<string, Pending>()

    constructor(
        private events: {
            frame: (message: Update) => void
            error: (message: string) => void
            closed: (retrying: boolean) => void
        },
    ) {}

    connect(id: string, role: ClientRole) {
        this.close()
        this.open(id, role, 0)
    }

    private open(id: string, role: ClientRole, attempt: number) {
        let faulted = false
        const url = new URL(`sessions/${encodeURIComponent(id)}/ws`, apiBase)
        url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:'
        url.searchParams.set('role', role)
        const socket = (this.socket = local.demo
            ? local.connect(id)
            : new WebSocket(url, role === 'observer' ? [latest, viewport] : viewport))
        let first = true
        const ready = () => {
            if (socket === this.socket && socket.readyState === WebSocket.OPEN) socket.send('ready')
        }
        socket.onmessage = ({ data }: MessageEvent<string>) => {
            if (socket !== this.socket) return
            try {
                const message: ServerMessage = JSON.parse(data)
                if (message.type !== 'Error') {
                    faulted = message.faulted
                    attempt = 0
                }
                this.receive(message)
                // Acknowledge the greeting and only the positions that consume
                // a credit (see Runtime::broadcast). Acknowledging command
                // replies too adds an outstanding frame on every keystroke.
                if (
                    !local.demo &&
                    message.type === 'Snapshot' &&
                    (message.mode === 'realtime' || ('protocol' in socket && socket.protocol === latest)) &&
                    (first ||
                        (!message.request_id &&
                            !message.snapshot.events?.length &&
                            !message.snapshot.impacts.length))
                ) {
                    first = false
                    requestAnimationFrame(ready)
                }
            } catch {
                this.events.error('Invalid session frame')
                socket.close()
            }
        }
        socket.onclose = () => {
            if (socket !== this.socket) return
            this.close()
            const retrying = !faulted && attempt < 5
            if (retrying) {
                this.retry = window.setTimeout(
                    () => this.open(id, role, attempt + 1),
                    Math.min(500 * 2 ** attempt, 4000),
                )
            }
            this.events.closed(retrying)
        }
    }

    private receive(message: ServerMessage) {
        const id = 'request_id' in message ? message.request_id : undefined
        const pending = id ? this.pending.get(id) : undefined
        if (id && pending) {
            clearTimeout(pending.timer)
            this.pending.delete(id)
        }
        if (message.type === 'Error') {
            if (pending) pending.reject(new Error(message.message))
            else if (!id) this.events.error(message.message)
            return
        }
        if (this.run && this.run !== message.run_id) this.cancel('Session reset')
        this.run = message.run_id
        this.events.frame(message)
        pending?.resolve(message)
        if (message.type === 'Faulted') {
            this.cancel(message.reason)
            this.events.error(message.reason)
        }
    }

    private cancel(reason: string) {
        for (const { timer, reject } of this.pending.values()) {
            clearTimeout(timer)
            reject(new Error(reason))
        }
        this.pending.clear()
    }

    close() {
        window.clearTimeout(this.retry)
        this.retry = undefined
        const socket = this.socket
        this.socket = undefined
        this.run = undefined
        this.cancel('Session disconnected')
        socket?.close()
    }

    private async send(build: (run: string) => ClientMessage) {
        const socket = this.socket
        if (!this.run || socket?.readyState !== WebSocket.OPEN)
            throw new Error('Session disconnected')
        const request_id = uuid()
        const request: Request = { ...build(this.run), request_id }
        socket.send(JSON.stringify(request))
        return new Promise<Update>((resolve, reject) => {
            const timer = window.setTimeout(() => {
                this.pending.delete(request_id)
                reject(new Error('Session response timed out'))
            }, 10000)
            this.pending.set(request_id, { timer, resolve, reject })
        })
    }

    getSnapshot() {
        return this.send(() => ({ type: 'GetSnapshot' }))
    }
    step(dt?: number) {
        return this.send((run_id) => ({ type: 'Step', run_id, dt }))
    }
    async setViewLoading(run_id: string, loading: boolean) {
        // Cleanup of a retired canvas must never release the next run's clock.
        if (this.run !== run_id) return
        try {
            await this.send(() => ({ type: 'SetViewLoading', run_id, loading }))
        } catch (e) {
            if (this.run === run_id && e instanceof Error) this.events.error(e.message)
        }
    }
    setPaused(paused: boolean) {
        return this.send((run_id) => ({ type: 'SetPaused', run_id, paused }))
    }
    reset() {
        return this.send((run_id) => ({ type: 'Reset', run_id }))
    }
    submit(command: Command) {
        return this.send((run_id) => ({ type: 'SubmitCommand', run_id, command }))
    }
}
