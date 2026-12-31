import { bind } from './wasm/transport'
import { loadProject, getNetworkView, createSession } from '@/api/http'
import { harborAvenue, samplePath, type Example } from '@/lib/examples'
import { useDownloads } from '@/store/downloads'
import { useUI } from '@/store/uiStore'
import { createRoot } from 'react-dom/client'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { TooltipProvider } from '@/components/ui/tooltip'
import { Workbench } from './shell/Workbench'
import './index.css'

function createCache() {
    return new QueryClient({ defaultOptions: { queries: { retry: 1, staleTime: 5000 } } })
}

// Use the same importer for an example opened from the docs and from the
// project menu. Only the default tour needs a session before React mounts.
export async function prepareDemo(
    engine: Worker,
    entry: Example | undefined,
    progress: (loaded: number, total: number) => void,
) {
    bind(engine)
    const cache = createCache()
    const unsubscribe = useDownloads.subscribe(({ received, total }) => progress(received, total))
    const project = await loadProject({ path: samplePath(entry ?? harborAvenue) }).finally(unsubscribe)
    const id = project.project_id
    const view = await getNetworkView(id)
    cache.setQueryData(['projects'], [project])
    cache.setQueryData(['network', id, project.revision], view)
    if (entry) {
        // useWorkspace selects the named camera or creates the requested route.
        useUI.getState().project(id)
    } else {
        const frame = await createSession({ project_id: id, mode: 'realtime', dt: 0.05 })
        cache.setQueryData(['session-view', frame.session_id], view)
        useUI.getState().join(frame.session_id, id)
    }
    return cache
}

export function mount(cache = createCache()) {
    const root = document.getElementById('root')
    if (!root) throw new Error('Missing application root')
    createRoot(root).render(
        <QueryClientProvider client={cache}>
            <TooltipProvider delayDuration={350}>
                <Workbench />
            </TooltipProvider>
        </QueryClientProvider>,
    )
}
