import { demo } from '@/wasm/transport'
import { report } from '@/store/notices'
import { useTranslation } from 'react-i18next'
import { useEffect, type ReactElement } from 'react'
import {
    CommandDialog,
    CommandInput,
    CommandList,
    CommandEmpty,
    CommandGroup,
    CommandItem,
} from '@/components/ui/command'
import { Tooltip, TooltipTrigger, TooltipContent } from '@/components/ui/tooltip'
import { CirclePlus, FolderOpen, Link2, Map, PanelsTopLeft } from 'lucide-react'
import { modes, useUI } from '@/store/uiStore'
import { samples, type WorkspaceData } from './useWorkspace'

export function Hint({ label, children }: { label: string; children: ReactElement }) {
    return (
        <Tooltip>
            <TooltipTrigger asChild>{children}</TooltipTrigger>
            <TooltipContent sideOffset={7}>{label}</TooltipContent>
        </Tooltip>
    )
}

export function Palette({ data }: { data: WorkspaceData }) {
    const { t } = useTranslation()
    const { palette, sessionId, toggle, mode: workspace } = useUI()
    useEffect(() => {
        function key(e: KeyboardEvent) {
            if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
                e.preventDefault()
                toggle('palette')
            }
        }
        window.addEventListener('keydown', key)
        return () => window.removeEventListener('keydown', key)
    }, [toggle])
    function run(action: () => void) {
        return () => {
            useUI.setState({ palette: false })
            action()
        }
    }
    return (
        <CommandDialog
            title={t('Command palette')}
            description={t('Search commands and projects…')}
            open={palette}
            onOpenChange={(open) => useUI.setState({ palette: open })}
            showCloseButton={false}
            className="top-[28%] translate-y-[-22%]"
        >
            <CommandInput placeholder={t('Search commands and projects…')} />
            <CommandList>
                <CommandEmpty>{t('No matching commands')}</CommandEmpty>
                <CommandGroup heading={t('Project')}>
                    <CommandItem onSelect={run(() => data.file.current?.click())}>
                        <FolderOpen />
                        {t('Open local file…')}
                    </CommandItem>
                    {samples.map((s) => (
                        <CommandItem key={s.file} onSelect={run(() => data.sample(s.file))}>
                            <Map />
                            {t('Load')} {s.name}
                        </CommandItem>
                    ))}
                </CommandGroup>
                {(workspace === 'simulate' || workspace === 'drive') && (
                    <CommandGroup heading={t('Session')}>
                        {!!data.active?.driving_lanes && (
                            <CommandItem onSelect={run(() => data.create.mutate('realtime'))}>
                                <CirclePlus />
                                {t('New realtime session')}
                            </CommandItem>
                        )}
                        {data.sessions
                            .filter((s) => s.session_id !== sessionId)
                            .map((s) => (
                                <CommandItem
                                    key={s.session_id}
                                    onSelect={run(() => data.connect(s.session_id))}
                                >
                                    <Link2 />
                                    {t('Connect to')} {s.session_id}
                                </CommandItem>
                            ))}
                        {!demo && sessionId && (
                            <CommandItem onSelect={run(() => data.copyLink().catch(report))}>
                                <Link2 />
                                {t('Copy driving link')}
                            </CommandItem>
                        )}
                    </CommandGroup>
                )}
                <CommandGroup heading={t('View')}>
                    {modes.map((mode) => (
                        <CommandItem
                            key={mode}
                            onSelect={run(() => useUI.getState().switchMode(mode))}
                        >
                            <PanelsTopLeft />
                            {t('Switch to')} <span className="capitalize">{t(mode)}</span>
                        </CommandItem>
                    ))}
                    {(['outline', 'drawer', 'inspector'] as const).map((p) =>
                        p === 'drawer' && workspace !== 'simulate' ? null : (
                            <CommandItem key={p} onSelect={run(() => toggle(p))}>
                                {t(p)}
                            </CommandItem>
                        ),
                    )}
                </CommandGroup>
            </CommandList>
        </CommandDialog>
    )
}
