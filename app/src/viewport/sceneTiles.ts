/** Additive detail, measured in the same XY metres as the road project. */
export type SceneTile = {
    path: string
    bounds: [number, number, number, number]
}

export function sceneTiles(path: string, entries: unknown): SceneTile[] {
    const base =
        path.startsWith('scenes/') || /^packages\/[\da-f-]{36}\/static\/scene\.glb$/i.test(path)
    if (!Array.isArray(entries) || !base || !path.endsWith('.glb')) return []
    const tiles: SceneTile[] = []
    const seen = new Set<string>()
    for (const entry of entries) {
        const { file, bounds } = entry ?? {}
        if (
            typeof file !== 'string' ||
            !/^[a-z0-9_-]+\.glb$/i.test(file) ||
            seen.has(file) ||
            !Array.isArray(bounds) ||
            bounds.length !== 4 ||
            !bounds.every(Number.isFinite) ||
            bounds[0] > bounds[2] ||
            bounds[1] > bounds[3]
        )
            continue
        seen.add(file)
        tiles.push({ path: path.slice(0, -4) + '/' + file, bounds: bounds as SceneTile['bounds'] })
    }
    return tiles
}

// One reader per mounted scene. Retain the original GLB after the much larger
// decoded model is evicted. GLTFLoader transfers slices, never this buffer.
export function tileReader<T>(
    read: (path: string, signal: AbortSignal) => Promise<ArrayBuffer>,
    decode: (path: string, signal: AbortSignal, bytes: ArrayBuffer) => Promise<T>,
    maxBytes: number,
) {
    const files = new Map<string, ArrayBuffer>()
    let retained = 0
    function forget(path: string) {
        retained -= files.get(path)?.byteLength ?? 0
        files.delete(path)
    }
    return async (path: string, signal: AbortSignal) => {
        signal.throwIfAborted()
        const bytes = files.get(path) ?? (await read(path, signal))
        if (bytes.byteLength && bytes.byteLength <= maxBytes) {
            forget(path)
            files.set(path, bytes)
            retained += bytes.byteLength
            for (const key of files.keys()) {
                if (retained <= maxBytes) break
                forget(key)
            }
        }
        signal.throwIfAborted()
        try {
            return await decode(path, signal, bytes)
        } catch (error) {
            // Camera motion can cancel parsing of a valid file. A genuine
            // decoding failure must allow a corrected file to be read again.
            if (!signal.aborted && files.get(path) === bytes) forget(path)
            throw error
        }
    }
}

// Keep a wider release radius to avoid reloading on every boundary crossing.
// The base scene stays visible even while streaming, offline or zoomed out.
export function tilePool<T>(
    tiles: SceneTile[],
    read: (path: string, signal: AbortSignal) => Promise<T>,
    show: (tile: T) => void,
    release: (tile: T) => void,
    warn: (error: unknown) => void,
    progress?: (ready: number, total: number) => void,
    reuse?: { maxBytes: number; hide: (model: T) => number },
) {
    const loaded = new Map<SceneTile, T>()
    const loading = new Map<SceneTile, AbortController>()
    const failed = new Map<SceneTile, number>()
    // One recently visited view can be detached from the scene graph. It
    // consumes no draw slots and has its own decoded-byte eviction limit.
    const recent = new Map<SceneTile, { model: T; bytes: number }>()
    let retained = 0
    let queue: SceneTile[] = []
    let warned = false
    let disposed = false
    let idle = false
    function retire(tile: SceneTile, model: T) {
        if (!reuse) return release(model)
        const bytes = reuse.hide(model)
        if (!(bytes >= 0 && bytes <= reuse.maxBytes)) return release(model)
        recent.set(tile, { model, bytes })
        retained += bytes
        for (const [key, old] of recent) {
            if (recent.size <= 16 && retained <= reuse.maxBytes) break
            retained -= old.bytes
            recent.delete(key)
            release(old.model)
        }
    }
    function publish() {
        if (disposed || idle || !progress) return
        let pending = queue.length
        for (const c of loading.values()) if (!c.signal.aborted) pending++
        progress(loaded.size, loaded.size + pending)
    }
    function pump() {
        while (!idle && loading.size < 2 && queue.length) {
            const tile = queue.shift()!
            const controller = new AbortController()
            loading.set(tile, controller)
            read(tile.path, controller.signal)
                .then((model) => {
                    if (controller.signal.aborted) return release(model)
                    loaded.set(tile, model)
                    show(model)
                })
                .catch((error) => {
                    if (controller.signal.aborted) return
                    failed.set(tile, performance.now() + 30_000)
                    if (!warned) warn(error)
                    warned = true
                })
                .finally(() => {
                    loading.delete(tile)
                    pump()
                })
        }
        publish()
    }
    function update(
        x: number,
        y: number,
        z: number,
        radius: number,
        visible?: (tile: SceneTile) => boolean,
        velocity?: { x: number; y: number },
    ) {
        if (disposed) return
        idle = false
        // Reserve the closest streets first, then look three seconds ahead.
        // The forward probe also warms turns just outside the current frustum.
        const speed = velocity ? Math.hypot(velocity.x, velocity.y) : 0
        const lead = Math.min(3, 80 / Math.max(speed, 1))
        const nextX = x + (velocity?.x ?? 0) * lead
        const nextY = y + (velocity?.y ?? 0) * lead
        const distance = (tile: SceneTile, x: number, y: number) => {
            const [a, b, c, d] = tile.bounds
            return Math.hypot(Math.max(a - x, x - c, 0), Math.max(b - y, y - d, 0), z)
        }
        const nearby = tiles
            .map((tile) => {
                const d = distance(tile, x, y)
                const warm = loaded.has(tile) || loading.has(tile)
                const wanted = radius > 0 && d < radius + (warm ? 125 : 0)
                // Preload the closest turn, then spend the remaining slots
                // on visible streets. Keep unused residents while there is
                // space, so looking over your shoulder needn't fetch them again.
                const future = speed > 1 && wanted ? distance(tile, nextX, nextY) : d
                const seen = wanted && (d < 45 || future < 45 || !visible || visible(tile))
                const priority = Math.min(d, Math.max(45, future + 15))
                return { tile, priority, seen, keep: wanted && (seen || warm) }
            })
            .filter(({ keep }) => keep)
            .sort((a, b) => Number(b.seen) - Number(a.seen) || a.priority - b.priority)
            .slice(0, 16)
            .map(({ tile }) => tile)
        // Reclaim before retiring. Swapping two full views should not evict
        // the one the user is returning to.
        for (const tile of nearby) {
            const entry = recent.get(tile)
            if (!entry) continue
            retained -= entry.bytes
            recent.delete(tile)
            loaded.set(tile, entry.model)
            show(entry.model)
        }
        for (const [tile, model] of loaded) {
            if (nearby.includes(tile)) continue
            retire(tile, model)
            loaded.delete(tile)
        }
        for (const [tile, controller] of loading) {
            if (!nearby.includes(tile)) controller.abort()
        }
        const now = performance.now()
        queue = nearby.filter(
            (tile) => !loaded.has(tile) && !loading.has(tile) && (failed.get(tile) ?? 0) <= now,
        )
        pump()
    }
    function dispose() {
        if (disposed) return
        disposed = true
        queue = []
        for (const controller of loading.values()) controller.abort()
        for (const model of loaded.values()) release(model)
        for (const { model } of recent.values()) release(model)
        loaded.clear()
        recent.clear()
        retained = 0
        progress?.(0, 0)
    }
    // A hidden street layer still owns its bounded working set. Finish
    // in-flight decodes but do not schedule work for the 2D camera.
    function suspend() {
        if (disposed || idle) return
        idle = true
        queue = []
        progress?.(0, 0)
    }
    return { update, suspend, dispose }
}
