// Bounds and lower-left tile coordinates are in the same metre grid as the
// OpenDRIVE roads. No browser-side projections or remote tile servers.
export type AerialTile = { file: string; x: number; y: number }
export interface Orthophoto {
    file: string
    bounds: [number, number, number, number]
    metresPerPixel: number
    source: string
    acquired: string
    credit: string
    sourceResolution: number
    syntheticDetail: boolean
    tileSize: number
    tiles: AerialTile[]
}

export const projectKey = (name: string) =>
    name
        .replace(/\.movara\.json$/i, '')
        .replace(/[\s_-]/g, '')
        .toLowerCase()

const validFile = (file: unknown) => typeof file === 'string' && /^aerial[\w-]*\.webp$/.test(file)
const positive = (n: unknown) => typeof n === 'number' && Number.isFinite(n) && n > 0

export function validOrthophoto(data: unknown): data is Orthophoto {
    if (!data || typeof data !== 'object') return false
    const m = data as Orthophoto
    const b = m.bounds
    return (
        validFile(m.file) &&
        Array.isArray(b) &&
        b.length === 4 &&
        b.every(Number.isFinite) &&
        b[0] < b[2] &&
        b[1] < b[3] &&
        [m.source, m.acquired, m.credit].every((s) => typeof s === 'string' && !!s.trim()) &&
        positive(m.metresPerPixel) &&
        positive(m.sourceResolution) &&
        typeof m.syntheticDetail === 'boolean' &&
        positive(m.tileSize) &&
        Array.isArray(m.tiles) &&
        m.tiles.length <= 4096 &&
        m.tiles.every(
            (tile) =>
                tile &&
                validFile(tile.file) &&
                Number.isFinite(tile.x) &&
                Number.isFinite(tile.y) &&
                tile.x >= b[0] &&
                tile.y >= b[1] &&
                tile.x + m.tileSize <= b[2] &&
                tile.y + m.tileSize <= b[3],
        )
    )
}

export type ProjectMap = Orthophoto & { url: string }

// Three XZ is east/south about a moving project origin. A decoded image uses
// lower-left UV coordinates. Return offsets in metres to keep large grids stable.
export function aerialFrame(map: Pick<Orthophoto, 'bounds'>, center: { x: number; z: number }) {
    const [west, south, east, north] = map.bounds
    return {
        x: center.x - west,
        y: -center.z - south,
        width: east - west,
        height: north - south,
        fade: Math.min(96, (east - west) / 8, (north - south) / 8),
    }
}
