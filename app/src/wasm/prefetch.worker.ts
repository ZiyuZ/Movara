// Transfer compressed source assets, leaving image decoding and GPU work to the street layer.
const active = new Map<string, AbortController>()
type Job = { url: string; path: string } | { cancel: string }

self.onmessage = async ({ data }: MessageEvent<Job>) => {
    if ('cancel' in data) {
        active.get(data.cancel)?.abort()
        return
    }
    const { url, path } = data
    const controller = new AbortController()
    active.set(path, controller)
    try {
        const signal = AbortSignal.any([controller.signal, AbortSignal.timeout(20000)])
        const response = await fetch(url, { priority: 'low', signal })
        if (response.ok) {
            const bytes = await response.arrayBuffer()
            self.postMessage({ path, bytes }, { transfer: [bytes] })
            return
        }
    } catch {
        // The foreground loader owns retries and error reporting.
    } finally {
        active.delete(path)
    }
    self.postMessage({ path })
}
export {}
