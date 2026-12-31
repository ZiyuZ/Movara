import { demo } from '@/wasm/transport'
import { notify, report } from '@/store/notices'
import { useTranslation } from 'react-i18next'
import { useEffect, useEffectEvent, type ReactElement } from 'react'
import {
    CommandDialog,
    CommandInput,
    CommandList,
    CommandEmpty,
    CommandGroup,
    CommandItem,
} from '@/components/ui/command'
import { Tooltip, TooltipTrigger, TooltipContent } from '@/components/ui/tooltip'
import {
    CirclePlus,
    Download,
    FileArchive,
    FilePlus2,
    FolderOpen,
    Keyboard,
    Layers,
    Link2,
    Map,
    Maximize,
    Moon,
    PanelsTopLeft,
    Play,
    Radar,
    RotateCcw,
    Settings as Gear,
    Waypoints,
} from 'lucide-react'
import { modes, useUI } from '@/store/uiStore'
import { usePreferences } from '@/store/preferences'
import { navigate, setProjection } from '@/store/camera'
import { chooseTheme, useTheme } from '@/store/theme'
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
    const exportFile = useEffectEvent(() => {
        const focus = document.activeElement
        if (focus?.closest('input, textarea, [contenteditable]')) {
            notify('info', t('Finish input before export'))
        } else if (data.traffic.dirty) {
            useUI.setState({ inspector: true })
            notify('info', t('Review pending draft'))
        } else if (data.files.blocked) {
            notify('info', t('Export busy'))
        } else data.files.download()
    })
    useEffect(() => {
        function key(e: KeyboardEvent) {
            if (
                e.defaultPrevented || e.isComposing || e.altKey || e.shiftKey ||
                !(e.ctrlKey || e.metaKey)
            ) return
            const key = e.key.toLowerCase()
            if (key === 's' && data.active?.editable) {
                e.preventDefault()
                if (!e.repeat && !document.querySelector('[role="dialog"]')) exportFile()
                return
            }
            if (key === 'k' && !e.repeat && (palette || !document.querySelector('[role="dialog"]'))) {
                e.preventDefault()
                toggle('palette')
            }
        }
        window.addEventListener('keydown', key)
        return () => window.removeEventListener('keydown', key)
    }, [toggle, palette, data.active?.editable])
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
                    <CommandItem disabled={data.load.isPending} onSelect={run(data.newProject)}>
                        <FilePlus2 />
                        {t('New project')}
                    </CommandItem>
                    <CommandItem onSelect={run(() => data.file.current?.click())}>
                        <FolderOpen />
                        {t('Open file or project…')}
                    </CommandItem>
                    {data.active?.editable && (
                        <>
                            <CommandItem
                                disabled={data.files.blocked}
                                onSelect={run(() => data.files.download())}
                            >
                                <Download />
                                {t('Export project')}
                                <kbd className="ml-auto">Ctrl S</kbd>
                            </CommandItem>
                            {!demo && (
                                <CommandItem
                                    disabled={data.files.blocked}
                                    onSelect={run(() => data.files.download('package'))}
                                >
                                    <FileArchive />
                                    {t('Export project package')}
                                </CommandItem>
                            )}
                            <CommandItem
                                disabled={data.files.blocked || !data.active.driving_lanes}
                                onSelect={run(() => data.files.download('xodr'))}
                            >
                                <Download />
                                {t('Export OpenDRIVE')}
                            </CommandItem>
                        </>
                    )}
                    {data.projects.map((project) => (
                        <CommandItem
                            key={project.project_id}
                            value={project.project_id}
                            keywords={[project.name, t('Loaded projects')]}
                            onSelect={run(() =>
                                data.navigate(() => useUI.getState().project(project.project_id)),
                            )}
                        >
                            <Waypoints />
                            <span className="truncate">{project.name}</span>
                            <code className="ml-auto">
                                {data.projects.some(
                                    (candidate) =>
                                        candidate.project_id !== project.project_id &&
                                        candidate.name === project.name,
                                ) && project.project_id.slice(0, 8) + ' · '}
                                r{project.revision}
                            </code>
                        </CommandItem>
                    ))}
                    {data.folders.map((item) => (
                        <CommandItem
                            key={item.key}
                            value={`local ${item.key} ${item.title} ${item.description}`}
                            onSelect={run(() => data.openFolder(item))}
                        >
                            <FolderOpen />
                            {t('Local projects')} · {item.title}
                        </CommandItem>
                    ))}
                    {samples.map((s) => (
                        <CommandItem key={s.file} onSelect={run(() => data.sample(s.file))}>
                            <Map />
                            {t('Load')} {t(s.name)}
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
                            .map((s, idx) => {
                                const name =
                                    data.launchName(s.session_id) ??
                                    data.projects.find((p) => p.project_id === s.project_id)
                                        ?.name ??
                                    t('Session')
                                return (
                                    <CommandItem
                                        key={s.session_id}
                                        value={s.session_id}
                                        keywords={[name, t(s.mode)]}
                                        onSelect={run(() => data.connect(s.session_id))}
                                    >
                                        <Link2 />
                                        <span className="truncate">
                                            {t('Connect to')} {name}
                                        </span>
                                        <code className="ml-auto">
                                            {t(s.mode)} · #{idx + 1}
                                        </code>
                                    </CommandItem>
                                )
                            })}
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
                            onSelect={run(() =>
                                data.navigate(() => useUI.getState().switchMode(mode)),
                            )}
                        >
                            <PanelsTopLeft />
                            {t('Switch to')} <span className="capitalize">{t(mode)}</span>
                        </CommandItem>
                    ))}
                    {(['outline', 'drawer', 'inspector'] as const).map((p) =>
                        data.empty ||
                        data.welcome ||
                        (p === 'drawer' && workspace !== 'simulate') ? null : (
                            <CommandItem key={p} onSelect={run(() => toggle(p))}>
                                {t(p)}
                            </CommandItem>
                        ),
                    )}
                    {!data.empty && !data.welcome && (
                        <>
                            <CommandItem onSelect={run(() => setProjection('auto'))}>
                                <Layers />
                                {t('Auto view')}
                            </CommandItem>
                            <CommandItem onSelect={run(() => setProjection('2d'))}>
                                <Map />
                                {t('Map view')}
                            </CommandItem>
                            <CommandItem onSelect={run(() => setProjection('3d'))}>
                                <Layers />
                                {t('Street view')}
                            </CommandItem>
                            <CommandItem onSelect={run(() => navigate('fit'))}>
                                <Maximize />
                                {t('Fit network')}
                            </CommandItem>
                            {workspace === 'drive' && (
                                <CommandItem
                                    onSelect={run(() =>
                                        usePreferences.setState((p) => ({ drivePip: !p.drivePip })),
                                    )}
                                >
                                    <Radar />
                                    {t('Tactical map')}
                                </CommandItem>
                            )}
                        </>
                    )}
                    {(workspace === 'simulate' || workspace === 'drive') &&
                        useUI.getState().status === 'connected' &&
                        useUI.getState().clock === 'realtime' &&
                        useUI.getState().role !== 'observer' &&
                        !useUI.getState().faulted &&
                        !useUI.getState().reviewing && (
                            <CommandItem
                                onSelect={run(() =>
                                    void data.client.setPaused(!useUI.getState().paused).catch(report),
                                )}
                            >
                                <Play />
                                {t('Play or pause simulation')}
                            </CommandItem>
                        )}
                    <CommandItem
                        onSelect={run(() =>
                            chooseTheme(useTheme.getState().theme === 'dark' ? 'light' : 'dark'),
                        )}
                    >
                        <Moon />
                        {t('Toggle theme')}
                    </CommandItem>
                    {!data.empty && !data.welcome && (
                        <CommandItem onSelect={run(() => useUI.getState().resetLayout())}>
                            <RotateCcw />
                            {t('Reset panel layout')}
                        </CommandItem>
                    )}
                    <CommandItem onSelect={run(() => useUI.setState({ shortcuts: true }))}>
                        <Keyboard />
                        {t('Keyboard shortcuts')}
                        <kbd className="ml-auto">?</kbd>
                    </CommandItem>
                    <CommandItem onSelect={run(() => useUI.setState({ settings: true }))}>
                        <Gear />
                        {t('Open settings')}
                        <kbd className="ml-auto">Ctrl ,</kbd>
                    </CommandItem>
                </CommandGroup>
            </CommandList>
        </CommandDialog>
    )
}
