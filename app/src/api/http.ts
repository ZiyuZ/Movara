import type {
    Frame,
    HealthResponse,
    NetworkView,
    ProjectInfo,
    ResetRequest,
    SessionInfo,
    SessionRequest,
    Source,
} from '@/generated'

export const apiBase = new URL('/api/', import.meta.env.VITE_SERVER_URL || window.location.origin)

async function request(path: string, method = 'GET', body?: Source | SessionRequest | ResetRequest) {
    const response = await fetch(new URL(path, apiBase), {
        method,
        headers: body ? { 'Content-Type': 'application/json' } : undefined,
        body: JSON.stringify(body),
    })
    if (!response.ok) {
        const detail = response.headers.get('content-type')?.includes('application/json')
            ? (await response.json()).error
            : await response.text()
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
async function post<T>(path: string, input: Source | SessionRequest | ResetRequest): Promise<T> {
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
