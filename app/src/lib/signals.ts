import type { NetworkView, SignalMarker3D } from '@/generated'

interface SignalIndex {
    fixtures: { s: SignalMarker3D; id: number | undefined; index: number }[]
    counts: Map<number, number>
}

const cache = new WeakMap<NetworkView, SignalIndex>()
// Prefer the compiled binding. Unbound roadside signs use the nearest junction.
// Resolve each marker once per project revision, consistently across views.
export function signalIndex(view: NetworkView) {
    const cached = cache.get(view)
    if (cached) return cached
    const centers = Object.entries(view.junction_centers)
    const counts = new Map<number, number>()
    const fixtures: SignalIndex['fixtures'] = []
    for (const [index, s] of view.signals.entries()) {
        if (s.stop_line) continue
        let id = s.junction_id ?? undefined
        let nearest = Infinity
        const { x, y, z } = s.position
        if (id == null)
            for (const [key, p] of centers) {
                const distance = (x - p.x) ** 2 + (y - p.y) ** 2 + (z - s.z_offset - p.z) ** 2
                if (distance < nearest) {
                    id = Number(key)
                    nearest = distance
                }
            }
        fixtures.push({ s, id, index })
        if (id !== undefined && s.dynamic) counts.set(id, (counts.get(id) ?? 0) + 1)
    }
    const index = { fixtures, counts }
    cache.set(view, index)
    return index
}
