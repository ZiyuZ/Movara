import type { Vector3 } from 'three'

// Expand each bound by the query radius once. A point then needs a single
// cell lookup. Insertion order is preserved for equally good curb candidates.
export function nearby<T>(
    items: T[],
    radius: number,
    ends: (item: T) => [Vector3, Vector3],
    cellSize = 24,
): (p: Vector3) => T[] {
    const bins = new Map<string, T[]>()
    const cell = (v: number) => Math.floor(v / cellSize)
    for (const item of items) {
        const [a, b] = ends(item)
        const x0 = cell(Math.min(a.x, b.x) - radius)
        const z0 = cell(Math.min(a.z, b.z) - radius)
        const x1 = cell(Math.max(a.x, b.x) + radius)
        const z1 = cell(Math.max(a.z, b.z) + radius)
        // Keep the original scan for extreme imported coordinates or unsampled spans.
        if (![x0, z0, x1, z1].every(Number.isSafeInteger) || (x1-x0+1)*(z1-z0+1) > 256)
            return () => items
        for (let x = x0; x <= x1; x++) {
            for (let z = z0; z <= z1; z++) {
                const key = x + ',' + z
                let bucket = bins.get(key)
                if (!bucket) bins.set(key, (bucket = []))
                bucket.push(item)
            }
        }
    }
    const empty: T[] = []
    return (p) => bins.get(cell(p.x) + ',' + cell(p.z)) ?? empty
}
