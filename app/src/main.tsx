import { bind, type Startup } from './wasm/transport'
import { useUI } from '@/store/uiStore'
import { createRoot } from 'react-dom/client'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { TooltipProvider } from '@/components/ui/tooltip'
import { Workbench } from './shell/Workbench'
import './index.css'

export function mount(initial?: Startup & { engine: Worker }) {
    const cache = new QueryClient({ defaultOptions: { queries: { retry: 1, staleTime: 5000 } } })
    if (initial) {
        bind(initial.engine)
        const { project, frame, view } = initial
        cache.setQueryData(['projects'], [project])
        cache.setQueryData(['session-view', frame.session_id], view)
        cache.setQueryData(['network', project.project_id, project.revision], view)
        useUI.getState().join(frame.session_id, project.project_id)
    }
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
