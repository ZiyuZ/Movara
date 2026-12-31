import type {
    Frame,
    WaitTrace,
    JunctionTiming,
    JunctionSignalSnapshot,
    ScenarioEvent,
    TaperReview,
    RoadState,
    RoadEdits,
    RoadUpdate,
    RoadHistory,
    XodrExport,
    HistoryRequest,
    TrafficPlansState,
    TrafficWrite,
    TrialRequest,
    TrialResult,
    TrafficVersion,
    PlannedWalk,
    RoutePreviewRequest,
    RoutePreviewResponse,
    HealthResponse,
    NetworkView,
    ProjectInfo,
    ResetRequest,
    SessionInfo,
    SessionRequest,
    Source,
} from '@/generated'

import { downloads } from '@/store/downloads'
import { samples, samplePath } from '@/lib/examples'
import * as local from '@/wasm/transport'
import { fileBody } from './projectFile'
import { importedProject, packagePath, type PackageChoice } from './package'

export const apiBase = new URL('/api/', import.meta.env.VITE_SERVER_URL || window.location.origin)

export function manifestUrl(projectId?: string) {
    const url = new URL('assets/manifest', apiBase)
    if (projectId) url.searchParams.set('project_id', projectId)
    return url
}

export class InvalidRequest extends Error {}
export class VersionConflict extends Error {}

export const sameTrafficVersion = (a: TrafficVersion, b: TrafficVersion) =>
    a.revision === b.revision && a.traffic_revision === b.traffic_revision

type RequestBody =
    | JunctionTiming
    | Source
    | File
    | SessionRequest
    | ResetRequest
    | TrialRequest
    | TrafficWrite
    | PlannedWalk
    | RoutePreviewRequest
    | HistoryRequest
    | RoadEdits
    | RoadHistory

async function request(path: string, method = 'GET', body?: RequestBody, signal?: AbortSignal) {
    const response = local.demo
        ? await local.request(path, method, body, signal)
        : await fetch(new URL(path, apiBase), {
              method,
              signal,
              headers: body ? { 'Content-Type': 'application/json' } : undefined,
              body: body instanceof File ? await fileBody(body) : JSON.stringify(body),
          })
    return checked(response)
}

async function checked(response: Response) {
    if (!response.ok) {
        const detail = response.headers.get('content-type')?.includes('application/json')
            ? (await response.json()).error
            : await response.text()
        if (response.status === 400) throw new InvalidRequest(detail || 'Request failed')
        if (response.status === 409) throw new VersionConflict(detail)
        throw new Error(
            detail ||
                `Server returned ${response.status}${response.statusText ? ' ' + response.statusText : ''}`,
        )
    }
    return response
}

async function get<T>(path: string, signal?: AbortSignal): Promise<T> {
    return (await request(path, 'GET', undefined, signal)).json()
}
async function post<T>(path: string, input: RequestBody): Promise<T> {
    return (await request(path, 'POST', input)).json()
}

function checkSeed(value: number) {
    if (!Number.isSafeInteger(value))
        throw new InvalidRequest('Choose a random seed up to 9007199254740991')
}

export async function safetyTrial(
    id: string,
    input: TrialRequest,
    signal: AbortSignal,
): Promise<TrialResult> {
    checkSeed(input.seed)
    return (await request(`projects/${id}/safety-trial`, 'POST', input, signal)).json()
}
export const health = () => get<HealthResponse>('health')
export const projects = () => get<ProjectInfo[]>('projects')
export type LocalProject = { key: string; path: string; title: string; description: string }
export const localProjects = () => get<LocalProject[]>('local-projects')
export const loadProject = async (source: Source | File | PackageChoice): Promise<ProjectInfo> => {
    if ('path' in source) {
        const example = samples.find(item => item.archive && samplePath(item) === source.path)
        if (example?.archive) {
            const transfer = downloads(new AbortController().signal, [])
            const bytes = await transfer.read(example.archive).finally(transfer.finish)
            const file = new File([bytes], example.file + '.movara.zip')
            return loadProject({ file, part: 'all' })
        }
    }
    if (!('part' in source)) return post<ProjectInfo>('projects', source)
    const { onStage, ...choice } = source
    if (local.demo) {
        const response = await checked(
            await local.request('projects/import/package', 'POST', choice, undefined, onStage),
        )
        const [project, keys]: [ProjectInfo, string[]] = await response.json()
        local.mount(project.project_id, keys, source.target?.project_id)
        return project
    }
    const reply = await checked(
        await fetch(new URL(packagePath(source), apiBase), {
            method: 'POST',
            headers: { 'Content-Type': 'application/zip', Accept: 'application/x-ndjson' },
            body: source.file,
        }),
    )
    return importedProject(reply, onStage)
}
export const getNetworkView = (id: string) => get<NetworkView>(`projects/${id}/network-view`)
export async function deleteProject(id: string) {
    await request(`projects/${id}`, 'DELETE')
    if (local.demo) local.packages.delete(id)
}
export const sessions = () => get<SessionInfo[]>('sessions')
export const createSession = (input: SessionRequest) => post<Frame>('sessions', input)
export const getSessionEvents = (id: string, signal: AbortSignal) =>
    get<ScenarioEvent[]>(`sessions/${id}/events`, signal)
export const getWaitTrace = (session: string, vehicle: number, signal: AbortSignal) =>
    get<WaitTrace>(`sessions/${session}/wait-trace/${vehicle}`, signal)
export const getSession = (id: string) => get<Frame>(`sessions/${id}`)
export const resetSession = (id: string, run_id: string) =>
    post<Frame>(`sessions/${id}/reset`, { run_id })
export async function deleteSession(id: string) {
    await request(`sessions/${id}`, 'DELETE')
}

const plansPath = (id: string) => `projects/${id}/traffic-plans`
export const getTrafficPlans = (id: string) => get<TrafficPlansState>(plansPath(id))
export async function putTrafficPlans(id: string, input: TrafficWrite): Promise<TrafficPlansState> {
    for (const plan of input.plans.plans) checkSeed(plan.seed)
    return (await request(plansPath(id), 'PUT', input)).json()
}
export const moveTrafficHistory = (id: string, input: HistoryRequest) =>
    post<TrafficPlansState>(plansPath(id) + '/history', input)
export const previewWalk = (id: string, walk: PlannedWalk) =>
    post<RoutePreviewResponse>(`projects/${id}/walk-preview`, walk)
export const previewRoute = (id: string, endpoints: RoutePreviewRequest) =>
    post<RoutePreviewResponse>(`projects/${id}/route-preview`, endpoints)

export const getSessionView = (id: string) => get<NetworkView>(`sessions/${id}/network-view`)
export const roadState = (id: string) => get<RoadState>(`projects/${id}/road-state`)
export const editRoads = (id: string, body: RoadEdits) =>
    post<RoadUpdate>(`projects/${id}/edits`, { ...body, preview: false })
export const roadHistory = (id: string, body: RoadHistory) =>
    post<RoadUpdate>(`projects/${id}/history`, body)
export const exportProject = (id: string) =>
    request(`projects/${id}/export/project`).then((r) => r.blob())
export async function exportPackage(id: string, progress: (loaded: number, total: number) => void) {
    const response = await request(`projects/${id}/export/package`)
    const total = Number(response.headers.get('Content-Length'))
    if (!response.body || !total) return response.blob()
    const reader = response.body.getReader()
    const chunks: BlobPart[] = []
    let received = 0
    for (;;) {
        const { done, value } = await reader.read()
        if (done) break
        received += value.byteLength
        chunks.push(value)
        progress(received, total)
    }
    return new Blob(chunks, { type: 'application/zip' })
}
export const exportXodr = (id: string) => get<XodrExport>(`projects/${id}/export/xodr`)

export const reviewTapers = (id: string, revision: number, speed: number) =>
    get<TaperReview[]>(`projects/${id}/review/tapers?design_kmh=${speed}&revision=${revision}`)

export const reviewSignals = (id: string, junction: number, timing: JunctionTiming) =>
    post<string | null>(`projects/${id}/review/signals/${junction}`, timing)
export const signalCycle = (id: string, junction: number, timing: JunctionTiming) =>
    post<JunctionSignalSnapshot[]>(`projects/${id}/signal-cycle/${junction}`, timing)
