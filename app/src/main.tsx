import '@fontsource-variable/inter/index.css'
import '@fontsource-variable/jetbrains-mono/index.css'
import { createRoot } from 'react-dom/client'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { TooltipProvider } from '@/components/ui/tooltip'
import { Toaster } from '@/components/ui/sonner'
import { Workbench } from './shell/Workbench'
import './index.css'

const cache = new QueryClient({ defaultOptions: { queries: { retry: 1, staleTime: 5000 } } })
const root = document.getElementById('root')
if (!root) throw new Error('Missing application root')
createRoot(root).render(
    <QueryClientProvider client={cache}>
        <TooltipProvider delayDuration={350}>
            <Workbench />
            <Toaster position="bottom-center" closeButton />
        </TooltipProvider>
    </QueryClientProvider>,
)
