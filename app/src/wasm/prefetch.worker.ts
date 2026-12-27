// Transfer compressed source assets, leaving image decoding and GPU work to the street layer.
self.onmessage = async ({ data }: MessageEvent<{ url: string; path: string }>) => {
    const { url, path } = data
    try {
        const response = await fetch(url, { priority: 'low', signal: AbortSignal.timeout(20000) })
        if (response.ok) {
            const bytes = await response.arrayBuffer()
            self.postMessage({ path, bytes }, { transfer: [bytes] })
            return
        }
    } catch {
        // The foreground loader owns retries and error reporting.
    }
    self.postMessage({ path })
}
export {}
