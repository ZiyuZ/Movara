import { create } from 'zustand'

declare const __STREET_SIZES__: Record<string, number>
const sizes = __STREET_SIZES__
export const assetBytes = (path: string) => sizes[path]
export const background: { take?: (path: string) => Promise<ArrayBuffer | undefined> | undefined } = {}
export const useDownloads = create(() => ({ received: 0, total: 0, pending: 0 }))

// Group concurrent libraries into a single batch, including files still in the queue.
export function downloads(signal: AbortSignal, files: string[]) {
    let remaining = files.reduce((n, path) => n + (sizes[path] ?? 0), 0)
    useDownloads.setState((s) => ({ pending: s.pending + 1, total: s.total + remaining }))
    let delta = 0
    let frame = 0
    let closed = false
    function flush() {
        frame = 0
        useDownloads.setState((s) => ({ received: s.received + delta }))
        delta = 0
    }
    function finish() {
        if (closed) return
        closed = true
        cancelAnimationFrame(frame)
        useDownloads.setState((s) =>
            s.pending === 1
                ? { pending: 0, total: 0, received: 0 }
                : {
                      pending: s.pending - 1,
                      total: s.total - remaining,
                      received: s.received + delta,
                  },
        )
    }
    async function read(path: string | URL) {
        signal.throwIfAborted()
        if (typeof path === 'string') {
            const transfer = background.take?.(path)
            if (transfer) {
                const bytes = await transfer
                signal.throwIfAborted()
                if (bytes) {
                    remaining -= bytes.byteLength
                    delta += bytes.byteLength
                    if (!frame) frame = requestAnimationFrame(flush)
                    return bytes
                }
            }
        }
        const timeout = new AbortController()
        const stop = () => timeout.abort()
        let timer = setTimeout(stop, 30000)
        try {
            const url = typeof path === 'string' ? import.meta.env.BASE_URL + path : path
            const response = await fetch(url, { signal: AbortSignal.any([signal, timeout.signal]) })
            if (!response.ok || !response.body) throw Error('Unavailable asset: ' + path)
            if (typeof path !== 'string' || !sizes[path]) {
                const bytes = response.headers.has('content-encoding')
                    ? 0
                    : Number(response.headers.get('content-length'))
                remaining += bytes
                useDownloads.setState((s) => ({ total: s.total + bytes }))
            }
            const reader = response.body.getReader()
            const chunks: Uint8Array<ArrayBuffer>[] = []
            for (;;) {
                const { value, done } = await reader.read()
                if (done) break
                if (closed) throw signal.reason
                clearTimeout(timer)
                timer = setTimeout(stop, 30000)
                chunks.push(value)
                remaining -= value.byteLength
                delta += value.byteLength
                if (!frame) frame = requestAnimationFrame(flush)
            }
            return new Blob(chunks).arrayBuffer()
        } finally {
            clearTimeout(timer)
        }
    }
    return { read, finish }
}
