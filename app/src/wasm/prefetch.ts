import { background } from '@/store/downloads'
import { usePreferences } from '@/store/preferences'
import {
    carlaCars,
    defaults,
    detailedCars,
    fleetFile,
    propFiles,
    scanFiles,
    skyFiles,
    treeFiles,
    urbanModels,
} from '@/lib/streetFiles'

function tourFiles() {
    const {
        lighting,
        modelQuality,
        detailedVehicle,
        carlaCars: realistic,
        city,
    } = usePreferences.getState()
    const files: string[] = []
    if (modelQuality !== 'geometry') {
        files.push(fleetFile)
        if (realistic) files.push(...carlaCars)
        const hero = detailedCars.get(defaults.vehicles[0])
        if (detailedVehicle && hero) files.push(hero)
        // The collision chapter uses the cars with working doors even in CARLA mode.
        files.push(
            ...defaults.vehicles,
            ...defaults.two_wheelers,
            ...defaults.pedestrians,
            ...Object.values(urbanModels),
        )
    }
    if (lighting !== 'performance') {
        files.push(...scanFiles)
        if (city) files.push(...treeFiles)
        if (lighting !== 'balanced') files.push(...skyFiles, ...propFiles)
    }
    return files
}

export function saveData() {
    const connection = 'connection' in navigator ? navigator.connection : undefined
    return (
        connection &&
        typeof connection === 'object' &&
        'saveData' in connection &&
        connection.saveData
    )
}

// The entire tour owns one queue, including a jump straight to driving.
export function prefetchStreet() {
    if (saveData()) return
    void import('@/viewport/Street3DLayer').catch(() => {})
    let worker: Worker
    try {
        worker = new Worker(new URL('./prefetch.worker.ts', import.meta.url), { type: 'module' })
    } catch {
        return
    }
    const base = new URL(import.meta.env.BASE_URL, location.href)
    const staged = new Map<string, Promise<ArrayBuffer | undefined>>()
    const pending = new Map<string, (bytes?: ArrayBuffer) => void>()
    const claimed = new Set<string>()
    let queue: string[] = []
    function pump() {
        while (queue.length && pending.size < 3) {
            const path = queue.shift()!
            if (claimed.has(path) || staged.has(path) || pending.has(path)) continue
            staged.set(path, new Promise((resolve) => pending.set(path, resolve)))
            worker.postMessage({ path, url: new URL(path, base).href })
        }
    }
    function refresh() {
        if (usePreferences.getState().enhancedWeather && navigator.gpu)
            void import('@/viewport/allWeather').catch(() => {})
        queue = tourFiles()
        // Foreground transfers are owned by their reader and must never be cancelled here.
        for (const path of staged.keys()) {
            if (queue.includes(path)) continue
            staged.delete(path)
            if (pending.has(path)) worker.postMessage({ cancel: path })
        }
        pump()
    }
    function take(path: string) {
        claimed.add(path)
        const bytes = staged.get(path)
        staged.delete(path)
        return bytes
    }
    const unsubscribe = usePreferences.subscribe(refresh)
    function stop() {
        unsubscribe()
        worker.terminate()
        for (const resolve of pending.values()) resolve()
        if (background.take === take) background.take = undefined
    }
    background.take = take
    worker.onerror = stop
    worker.onmessage = ({
        data: { path, bytes },
    }: MessageEvent<{ path: string; bytes?: ArrayBuffer }>) => {
        pending.get(path)?.(bytes)
        pending.delete(path)
        pump()
    }
    refresh()
    return stop
}
