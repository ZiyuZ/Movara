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

// Keep a wider release radius to avoid reloading on every boundary crossing.
// The base scene stays visible even while streaming, offline or zoomed out.
export function tilePool<T>(
    tiles: SceneTile[],
    read: (path: string, signal: AbortSignal) => Promise<T>,
    show: (tile: T) => void,
    release: (tile: T) => void,
    warn: (error: unknown) => void,
    progress?: (ready: number, total: number) => void,
) {
    const loaded = new Map<SceneTile, T>()
    const loading = new Map<SceneTile, AbortController>()
    const failed = new Map<SceneTile, number>()
    let queue: SceneTile[] = []
    let warned = false
    let disposed = false
    let idle = false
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
    ) {
        if (disposed) return
        idle = false
        const distance = (tile: SceneTile) => {
            const [a, b, c, d] = tile.bounds
            return Math.hypot(Math.max(a - x, x - c, 0), Math.max(b - y, y - d, 0), z)
        }
        const nearby = tiles
            .map((tile) => {
                const d = distance(tile)
                const warm = loaded.has(tile) || loading.has(tile)
                const wanted = radius > 0 && d < radius + (warm ? 125 : 0)
                // Preload the closest turn, then spend the remaining slots
                // on visible streets. Keep unused residents while there is
                // space, so looking over your shoulder needn't fetch them again.
                const seen = wanted && (d < 45 || !visible || visible(tile))
                return { tile, d, seen, keep: wanted && (seen || warm) }
            })
            .filter(({ keep }) => keep)
            .sort((a, b) => Number(b.seen) - Number(a.seen) || a.d - b.d)
            .slice(0, 16)
            .map(({ tile }) => tile)
        for (const [tile, model] of loaded) {
            if (nearby.includes(tile)) continue
            release(model)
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
        loaded.clear()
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
