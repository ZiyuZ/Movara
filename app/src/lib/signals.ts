import type { NetworkView, SignalMarker3D } from '@/generated'

interface SignalIndex {
    fixtures: { s: SignalMarker3D; id: number | undefined }[]
    counts: Map<number, number>
}

const cache = new WeakMap<NetworkView, SignalIndex>()
// NetworkView has fixture positions but no explicit signal-to-junction link.
// Resolve each marker once per project revision, consistently across views.
export function signalIndex(view: NetworkView) {
    const cached = cache.get(view)
    if (cached) return cached
    const centers = Object.entries(view.junction_centers)
    const counts = new Map<number, number>()
    const fixtures: SignalIndex['fixtures'] = []
    for (const s of view.signals) {
        if (s.stop_line || (!s.dynamic && !s.sign)) continue
        let id: number | undefined
        let nearest = Infinity
        const { x, y, z } = s.position
        for (const [key, p] of centers) {
            const distance = (x - p.x) ** 2 + (y - p.y) ** 2 + (z - s.z_offset - p.z) ** 2
            if (distance < nearest) {
                id = Number(key)
                nearest = distance
            }
        }
        fixtures.push({ s, id })
        if (id !== undefined && s.dynamic) counts.set(id, (counts.get(id) ?? 0) + 1)
    }
    const index = { fixtures, counts }
    cache.set(view, index)
    return index
}
