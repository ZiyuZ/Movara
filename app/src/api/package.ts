import type { ProjectInfo } from '@/generated'

export type PackageSummary = {
    name: string
    roads: number
    plans: number
    active: number
    scene: boolean
    tiles: number
    aerial: boolean
    images: number
    vehicles: number
    vehicle_details?: number
    opendrive: boolean
}
export type ImportStage = 'check' | 'build' | 'traffic'
export type PackageChoice = {
    onStage?: (stage: ImportStage) => void
    file: File
    part: 'all' | 'static' | 'traffic'
    target?: Pick<ProjectInfo, 'project_id' | 'revision'>
}
export function packagePath(choice: PackageChoice) {
    const query = new URLSearchParams({ part: choice.part })
    if (choice.part === 'traffic' && choice.target) {
        query.set('target', choice.target.project_id)
        query.set('revision', String(choice.target.revision))
    }
    return 'projects/import/package?' + query
}

export async function importedProject(response: Response, onStage?: PackageChoice['onStage']): Promise<ProjectInfo> {
    if (!response.headers.get('content-type')?.includes('application/x-ndjson'))
        return response.json()
    const reader = response.body?.pipeThrough(new TextDecoderStream()).getReader()
    let buffer = ''
    while (reader) {
        const { value, done } = await reader.read()
        if (done) break
        const lines = (buffer + value).split('\n')
        buffer = lines.pop()!
        for (const line of lines) {
            const update: { stage: ImportStage } | { project: ProjectInfo } | { error: string } = JSON.parse(line)
            if ('error' in update) throw Error(update.error)
            if ('project' in update) return update.project
            onStage?.(update.stage)
        }
    }
    throw Error('Import interrupted')
}

// Both versions put a small, stored manifest at the front, so choosing what to
// import needs neither an upload nor decoding any user-controlled ZIP data.
// The host validates the whole archive independently, including CRCs.
export async function packagePreview(file: Blob): Promise<PackageSummary> {
    if (file.size > 256 * 1024 * 1024) throw Error('Project package exceeds 256 MiB')
    try {
        const data = await file.slice(0, 30 + 64 * 1024 + 512).arrayBuffer()
        const view = new DataView(data)
        const read = (i: number, n: number) =>
            new TextDecoder('utf-8', { fatal: true }).decode(new Uint8Array(data, i, n))
        const name = view.getUint16(26, true)
        const extra = view.getUint16(28, true)
        const size = view.getUint32(18, true)
        if (
            view.getUint32(0, true) !== 0x04034b50 ||
            view.getUint16(6, true) & 9 ||
            view.getUint16(8, true) !== 0 ||
            size === 0 ||
            size > 64 * 1024 ||
            view.getUint32(22, true) !== size ||
            extra > 480 ||
            name !== 13 ||
            read(30, name) !== 'manifest.json'
        )
            throw Error()
        const m = JSON.parse(read(30 + name + extra, size))
        if (
            m.format !== 'movara-project' ||
            !(m.version === 1
                ? (m.vehicle_details ?? 0) === 0
                : m.version === 2 &&
                  Number.isSafeInteger(m.vehicle_details) &&
                  m.vehicle_details > 0 &&
                  m.vehicle_details <= m.vehicles) ||
            typeof m.name !== 'string' ||
            ![m.roads, m.plans, m.active, m.tiles, m.images, m.vehicles].every(
                (n) => Number.isSafeInteger(n) && n >= 0,
            ) ||
            ![m.scene, m.aerial, m.opendrive].every((b) => typeof b === 'boolean') ||
            m.active >= m.plans
        )
            throw Error()
        return m
    } catch {
        throw Error('Invalid Movara package')
    }
}
