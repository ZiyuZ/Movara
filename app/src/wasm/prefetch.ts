import { streetFiles, background } from '@/store/downloads'
import { usePreferences } from '@/store/preferences'

// Keep only one tour's unread bytes. Foreground reads take ownership even if
// the transfer is still running, and jump ahead of work not yet dispatched.
export function prefetchStreet(signal: AbortSignal) {
    const { lighting, modelQuality, detailedVehicle, carlaCars, city } = usePreferences.getState()
    const full = lighting === 'high' || lighting === 'ultra'
    const queue = streetFiles.filter((path) => {
        if (path.startsWith('assets/trees/')) return city && lighting !== 'performance'
        if (path.startsWith('assets/cc0/actors/'))
            return (
                modelQuality !== 'geometry' &&
                (!path.includes('/detail/') ||
                    (detailedVehicle && path.endsWith('family-sedan.glb')))
            )
        if (path.startsWith('assets/carla/'))
            return modelQuality !== 'geometry' && (carlaCars || path.endsWith('_g2.glb'))
        if (!path.startsWith('assets/cc0/')) return false
        if (
            path.endsWith('.hdr') ||
            path.includes('/wear') ||
            path.endsWith('/street_furniture.glb')
        )
            return full
        return lighting !== 'performance' && path.endsWith('.webp')
    })
    // Warm the modules without constructing a scene or allocating GPU buffers.
    // The normal lazy loaders remain responsible for errors and recovery.
    void import('@/viewport/Street3DLayer').catch(() => {})
    if (usePreferences.getState().enhancedWeather && navigator.gpu)
        void import('@/viewport/allWeather').catch(() => {})
    if (!queue.length) return
    let worker: Worker
    try {
        worker = new Worker(new URL('./prefetch.worker.ts', import.meta.url), { type: 'module' })
    } catch {
        return
    }
    const base = new URL(import.meta.env.BASE_URL, location.href)
    const stagedDownloads = new Map<string, Promise<ArrayBuffer | undefined>>()
    const pending = new Map<string, (bytes?: ArrayBuffer) => void>()
    function next() {
        const path = queue.shift()
        if (!path) {
            if (!pending.size) worker.terminate()
            return
        }
        const bytes = new Promise<ArrayBuffer | undefined>((resolve) => pending.set(path, resolve))
        stagedDownloads.set(path, bytes)
        worker.postMessage({ path, url: new URL(path, base).href })
    }
    function stop() {
        worker.terminate()
        for (const resolve of pending.values()) resolve()
        stagedDownloads.clear()
        background.take = undefined
    }
    signal.addEventListener('abort', stop, { once: true })
    worker.onerror = stop
    worker.onmessage = ({
        data: { path, bytes },
    }: MessageEvent<{ path: string; bytes?: ArrayBuffer }>) => {
        pending.get(path)?.(bytes)
        pending.delete(path)
        next()
    }
    // Once real requests begin, leave unstarted files to the foreground.
    background.take = (path) => {
        const index = queue.indexOf(path)
        if (index >= 0) queue.splice(index, 1)
        const transfer = stagedDownloads.get(path)
        stagedDownloads.delete(path)
        return transfer
    }
    for (let i = 0; i < 3; i++) next()
}
