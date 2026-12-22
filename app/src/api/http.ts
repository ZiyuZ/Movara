import type {
    Frame,
    TaperReview,
    RoadState,
    RoadEdits,
    RoadUpdate,
    RoadHistory,
    XodrExport,
    HistoryRequest,
    TrafficPlansState,
    TrafficWrite,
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

export const apiBase = new URL('/api/', import.meta.env.VITE_SERVER_URL || window.location.origin)

export class InvalidRequest extends Error {}
export class VersionConflict extends Error {}

async function request(
    path: string,
    method = 'GET',
    body?:
        | Source
        | SessionRequest
        | ResetRequest
        | TrafficWrite
        | RoutePreviewRequest
        | HistoryRequest
        | RoadEdits
        | RoadHistory,
) {
    const response = await fetch(new URL(path, apiBase), {
        method,
        headers: body ? { 'Content-Type': 'application/json' } : undefined,
        body: JSON.stringify(body),
    })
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

async function get<T>(path: string): Promise<T> {
    return (await request(path)).json()
}
async function post<T>(
    path: string,
    input:
        | Source
        | SessionRequest
        | ResetRequest
        | TrafficWrite
        | RoutePreviewRequest
        | HistoryRequest
        | RoadEdits
        | RoadHistory,
): Promise<T> {
    return (await request(path, 'POST', input)).json()
}

export const health = () => get<HealthResponse>('health')
export const projects = () => get<ProjectInfo[]>('projects')
export const loadProject = (source: Source) => post<ProjectInfo>('projects', source)
export const getNetworkView = (id: string) => get<NetworkView>(`projects/${id}/network-view`)
export async function deleteProject(id: string) {
    await request(`projects/${id}`, 'DELETE')
}
export const sessions = () => get<SessionInfo[]>('sessions')
export const createSession = (input: SessionRequest) => post<Frame>('sessions', input)
export const getSession = (id: string) => get<Frame>(`sessions/${id}`)
export const resetSession = (id: string, run_id: string) =>
    post<Frame>(`sessions/${id}/reset`, { run_id })
export async function deleteSession(id: string) {
    await request(`sessions/${id}`, 'DELETE')
}

const plansPath = (id: string) => `projects/${id}/traffic-plans`
export const getTrafficPlans = (id: string) => get<TrafficPlansState>(plansPath(id))
export async function putTrafficPlans(id: string, input: TrafficWrite): Promise<TrafficPlansState> {
    return (await request(plansPath(id), 'PUT', input)).json()
}
export const moveTrafficHistory = (id: string, input: HistoryRequest) =>
    post<TrafficPlansState>(plansPath(id) + '/history', input)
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
export const exportXodr = (id: string) => get<XodrExport>(`projects/${id}/export/xodr`)

export const reviewTapers = (id: string, revision: number, speed: number) =>
    get<TaperReview[]>(`projects/${id}/review/tapers?design_kmh=${speed}&revision=${revision}`)
