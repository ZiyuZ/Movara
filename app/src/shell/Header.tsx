import { usePreparation } from '@/store/loading'
import { useCamera } from '@/store/camera'
import { reveal } from '@/lib/reveal'
import { setSound, useSoundActivation } from '@/audio/playback'
import { demo } from '@/wasm/transport'
import { restartTour } from '@/wasm/restart'
import { articleLink } from '@/lib/examples'
import { notify, report } from '@/store/notices'
import { RoadBar, RoadFiles } from '@/road/RoadBar'
import { TrafficBar } from '@/traffic/TrafficBar'
import { recorder } from '@/store/recorder'
import { useTranslation } from 'react-i18next'
import { Settings } from './Settings'
import { demoPresets, usePreferences } from '@/store/preferences'
import { useState } from 'react'
import {
    ArrowUp,
    BookOpen,
    Timer,
    Volume2,
    VolumeX,
    TrafficCone,
    ArrowRightLeft,
    ChevronDown,
    CirclePlus,
    FolderOpen,
    Link2,
    Map,
    PanelBottom,
    PanelLeft,
    PanelRight,
    Pause,
    Play,
    Radio,
    RotateCcw,
    Search,
    StepForward,
    Unplug,
    Waypoints,
    CarFront,
    Route,
    Check,
    Copy,
    MonitorPlay,
    TriangleAlert,
} from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import {
    DropdownMenu as Menu,
    DropdownMenuContent as Content,
    DropdownMenuItem as Item,
    DropdownMenuLabel as Label,
    DropdownMenuSeparator as Divider,
    DropdownMenuTrigger as Trigger,
} from '@/components/ui/dropdown-menu'
import {
    Dialog,
    DialogContent,
    DialogHeader,
    DialogFooter,
    DialogDescription,
    DialogTitle,
} from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Separator } from '@/components/ui/separator'
import { modes, useUI } from '@/store/uiStore'
import { Hint } from './Actions'
import { recordingRange, roleName, samples, useFrameInfo, type WorkspaceData } from './useWorkspace'

const icons = { road: Route, traffic: TrafficCone, simulate: MonitorPlay, drive: CarFront }

function Clock() {
    const frame = useFrameInfo()
    const ms = Math.round((frame?.sim_time ?? 0) * 1000)
    return (
        <time>
            <Timer aria-hidden="true" />
            {[Math.floor(ms / 3600000), Math.floor(ms / 60000) % 60, Math.floor(ms / 1000) % 60]
                .map((n) => String(n).padStart(2, '0'))
                .join(':')}
            <span>.{String(ms % 1000).padStart(3, '0')}</span>
        </time>
    )
}

function RevisionAlert({ data }: { data: WorkspaceData }) {
    const { t } = useTranslation()
    const frame = useFrameInfo()
    const defaultClock = usePreferences((s) => s.clock)
    const { role, status } = useUI()
    if (
        status !== 'connected' ||
        !frame ||
        !data.active ||
        frame.project_id !== data.active.project_id ||
        frame.revision === data.active.revision
    )
        return null
    return (
        <div className="revision-alert" role="status">
            <TriangleAlert />
            <span>{t('Road updated', { revision: data.active.revision })}</span>
            {role !== 'observer' && (
                <Button
                    size="xs"
                    variant="outline"
                    disabled={!data.active.driving_lanes || data.create.isPending}
                    onClick={() => data.create.mutate(defaultClock)}
                >
                    <RotateCcw />
                    {t('Restart with latest road')}
                </Button>
            )}
        </div>
    )
}

function RecordingSummary() {
    useFrameInfo()
    return <span className="text-xs tabular-nums text-muted-foreground">{recordingRange()}</span>
}

function Transport({ data }: { data: WorkspaceData }) {
    const { t } = useTranslation()
    const { clock, faulted, role, status, paused, drawer, runId, reviewing } = useUI()
    const [resetRun, confirmReset] = useState<string>()
    const [busy, setBusy] = useState(false)
    const start =
        status === 'idle' &&
        !!data.active?.driving_lanes &&
        role !== 'observer' &&
        !data.create.isPending
    const disabled = reviewing || (!start && status !== 'connected') || role === 'observer' || busy
    function execute(action: () => Promise<unknown>) {
        setBusy(true)
        action().catch(report).finally(() => setBusy(false))
    }
    const actions = [
        {
            icon: paused || start ? Play : Pause,
            name: paused || start ? t('Play') : t('Pause'),
            blocked: !start && (faulted || clock !== 'realtime'),
            action: () => data.client.setPaused(!paused),
        },
        {
            icon: StepForward,
            name: t('Step'),
            blocked: faulted || clock !== 'lockstep',
            action: () => data.client.step(),
        },
        { icon: RotateCcw, name: t('Reset'), blocked: start, action: () => data.client.reset() },
    ]
    return (
        <div className="transport flex items-center gap-1">
            {actions.map(({ name, icon: Icon, blocked, action }) => (
                <Hint key={name} label={name}>
                    <span>
                        <Button
                            size="icon-xs"
                            variant={Icon === Play || Icon === Pause ? 'default' : 'ghost'}
                            aria-label={name}
                            disabled={blocked || disabled}
                            onClick={() => {
                                if (start) {
                                    data.create.mutate('realtime')
                                    return
                                }
                                if (Icon === RotateCcw && runId) {
                                    confirmReset(runId)
                                    return
                                }
                                execute(action)
                            }}
                        >
                            <Icon />
                        </Button>
                    </span>
                </Hint>
            ))}
            <Clock />
            <Dialog
                open={!!resetRun && resetRun === runId}
                onOpenChange={() => confirmReset(undefined)}
            >
                <DialogContent className="sm:max-w-md gap-3 p-4">
                    <DialogHeader>
                        <DialogTitle>{t('Reset run?')}</DialogTitle>
                        <DialogDescription>{t('Reset warning')}</DialogDescription>
                        <RecordingSummary />
                    </DialogHeader>
                    <DialogFooter>
                        <Button size="sm" variant="outline" onClick={() => confirmReset(undefined)}>
                            {t('Cancel')}
                        </Button>
                        <Button size="sm" variant="outline" onClick={recorder.download}>
                            {t('Export recording')}
                        </Button>
                        <Button
                            size="sm"
                            variant="destructive"
                            disabled={disabled}
                            onClick={() => {
                                confirmReset(undefined)
                                execute(() => data.client.reset())
                            }}
                        >
                            {t('Reset')}
                        </Button>
                    </DialogFooter>
                </DialogContent>
            </Dialog>
            {reviewing && !drawer && (
                <Button size="xs" variant="outline" onClick={recorder.live}>
                    {t('Return to live')}
                </Button>
            )}
        </div>
    )
}

function SessionMenu({ data }: { data: WorkspaceData }) {
    const { t } = useTranslation()
    const { sessionId, clock, status } = useUI()
    const [open, setOpen] = useState(false)
    const [id, setId] = useState('')
    const activeIndex = sessionId
        ? data.sessions.findIndex((s) => s.session_id === sessionId)
        : -1
    const launchLabel = sessionId ? data.launchName(sessionId) : undefined
    const modeLabel =
        clock === 'realtime' ? t('Realtime') : clock ? t('Lockstep') : t('Session')
    return (
        <>
            <Menu>
                <Trigger asChild>
                    <Button variant="ghost" size="xs" aria-label={t('Session menu')}>
                        <Radio className={status === 'connected' ? 'text-primary' : ''} />
                        {sessionId ? (
                            <span className="session-name">
                                <span className="max-w-40 truncate">
                                    {launchLabel ?? modeLabel}
                                </span>
                                {!launchLabel && data.sessions.length > 1 && activeIndex >= 0 && (
                                    <code>#{activeIndex + 1}</code>
                                )}
                            </span>
                        ) : (
                            t('Sessions')
                        )}
                        <ChevronDown />
                    </Button>
                </Trigger>
                <Content align="start" className="w-80">
                    <Item
                        disabled={!data.active?.driving_lanes || data.create.isPending}
                        onSelect={() => data.create.mutate('realtime')}
                    >
                        <Play />
                        {t('New realtime session')}
                    </Item>
                    <Item
                        disabled={!data.active?.driving_lanes || data.create.isPending}
                        onSelect={() => data.create.mutate('lockstep')}
                    >
                        <StepForward />
                        {t('New lockstep session')}
                    </Item>
                    {!demo && (
                        <Item onSelect={() => setOpen(true)}>
                            <ArrowRightLeft />
                            {t('Connect by ID…')}
                        </Item>
                    )}
                    {data.sessions.length > 0 && (
                        <>
                            <Divider />
                            <Label>{t(demo ? 'Sessions' : 'Shared sessions')}</Label>
                        </>
                    )}
                    {data.sessions.map((s, idx) => (
                        <Item
                            key={s.session_id}
                            onSelect={() => {
                                if (s.session_id !== sessionId || status !== 'connected')
                                    data.connect(s.session_id)
                            }}
                        >
                            {s.session_id === sessionId ? <Check /> : <Radio />}
                            <span className="min-w-0 truncate">
                                {data.projects.find((p) => p.project_id === s.project_id)?.name ??
                                    t('Session')}
                                {data.launchName(s.session_id) && (
                                    <span className="block truncate text-muted-foreground">
                                        {data.launchName(s.session_id)}
                                    </span>
                                )}
                            </span>
                            <code className="ml-auto text-muted-foreground">
                                {t(s.mode)} · r{s.revision}
                                {data.sessions.length > 1 ? ` · #${idx + 1}` : ''}
                            </code>
                        </Item>
                    ))}
                    {sessionId && (
                        <>
                            <Divider />
                            {!demo && (
                                <Item
                                    onSelect={() =>
                                        navigator.clipboard
                                            ?.writeText(sessionId)
                                            .then(() => notify('success', t('ID copied')))
                                            .catch(report)
                                    }
                                >
                                    <Copy />
                                    {t('Copy {{name}} ID', { name: t('Session') })}
                                </Item>
                            )}
                            <Item onSelect={useUI.getState().disconnect}>
                                <Unplug />
                                {t('Disconnect')}
                            </Item>
                        </>
                    )}
                </Content>
            </Menu>
            <Dialog open={open} onOpenChange={setOpen}>
                <DialogContent className="sm:max-w-sm">
                    <DialogHeader>
                        <DialogTitle>{t('Connect to session')}</DialogTitle>
                        <DialogDescription>
                            {t('Enter the session ID from another window.')}
                        </DialogDescription>
                    </DialogHeader>
                    <form
                        className="space-y-3"
                        onSubmit={(e) => {
                            e.preventDefault()
                            if (data.welcome) useUI.getState().switchMode('simulate')
                            data.connect(id.trim())
                            setOpen(false)
                        }}
                    >
                        <Input
                            aria-label={t('Session ID')}
                            required
                            placeholder={t('Session ID')}
                            pattern="[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}"
                            value={id}
                            onChange={(e) => setId(e.target.value)}
                        />
                        <Button type="submit" size="sm">
                            {t('Connect')}
                        </Button>
                    </form>
                </DialogContent>
            </Dialog>
        </>
    )
}

function DemoQuality({ hasView }: { hasView: boolean }) {
    const { t } = useTranslation()
    const busy = usePreparation((s) => !!s.switching)
    const selected = usePreferences((p) =>
        Object.values(demoPresets).find(
            (preset) =>
                p.lighting === preset.lighting &&
                p.enhancedWeather === preset.enhancedWeather &&
                p.detailedVehicle === preset.detailedVehicle,
        ),
    )
    return (
        <ToggleGroup
            data-demo-quality=""
            disabled={busy}
            type="single"
            aria-label={t('Lighting quality')}
            className="rounded-sm bg-muted p-0.5"
            value={selected?.lighting ?? ''}
            onValueChange={(value) => {
                if (value !== 'high' && value !== 'performance') return
                // Paint the overlay before changing DPR and rebuilding the render passes.
                usePreparation.setState({ switching: 'starting' })
                requestAnimationFrame(() =>
                    requestAnimationFrame(() => {
                        usePreferences.setState(demoPresets[value])
                        usePreparation.setState({ switching: 'applying' })
                        if (!hasView || !useCamera.getState().street)
                            requestAnimationFrame(() =>
                                usePreparation.setState({ switching: undefined }),
                            )
                    }),
                )
            }}
        >
            <ToggleGroupItem value="high" title={t('Detailed cars and enhanced weather')}>
                {t('Quality')}
            </ToggleGroupItem>
            <ToggleGroupItem value="performance" title={t('Reduce graphics load')}>
                {t('Smooth')}
            </ToggleGroupItem>
        </ToggleGroup>
    )
}

export function Header({ data }: { data: WorkspaceData }) {
    const { t, i18n } = useTranslation()
    const ui = useUI()
    const edited = data.active && data.files.edits[data.active.project_id]
    const language = i18n.language === 'zh' ? 'zh' : 'en'
    const article = articleLink(data.example, language)
    const guideLabel = article ? t('Scene preview') : t('User guide')
    const replay = data.example?.tour ? data.playTour : demo ? restartTour : undefined
    const tourLabel = t(data.example?.tour ? 'Station tour' : 'Replay tour')
    const sound = useSoundActivation()
    const soundAction = t(sound ? 'Mute street sounds' : 'Enable street sounds')
    const defaultClock = usePreferences((s) => s.clock)
    const editor = ui.mode === 'road' || ui.mode === 'traffic'

    return (
        <header>
            <div className="bar titlebar">
                <div className="flex items-center min-w-0 gap-2">
                    <span className="brand">
                        <svg
                            width="21"
                            height="18"
                            viewBox="0 0 28 24"
                            fill="none"
                            aria-hidden="true"
                        >
                            <path
                                d="M2 20L8 4L14 17L20 4L26 20"
                                stroke="currentColor"
                                strokeWidth="4"
                                strokeLinejoin="round"
                            />
                        </svg>
                        <b>Movara</b>
                        {(demo || (article && import.meta.env.BASE_URL.endsWith('/demo/'))) && (
                            <a
                                href={article ?? (language === 'zh' ? '../docs/zh/workbench.html' : '../docs/en/README.html')}
                                target="_blank"
                                rel="noopener"
                                title={guideLabel}
                                aria-label={guideLabel}
                                className="text-xs text-primary hover:underline whitespace-nowrap"
                            >
                                <span>{guideLabel} ↗</span>
                                <BookOpen />
                            </a>
                        )}
                    </span>
                    <Separator orientation="vertical" />
                    <Menu>
                        <Trigger asChild>
                            <Button
                                variant="ghost"
                                size="sm"
                                aria-label={t('Project menu')}
                                aria-description={
                                    edited ? t('Unexported edits') : data.active?.name
                                }
                                className="project-menu relative min-w-0 max-w-52 shrink"
                            >
                                <FolderOpen />
                                <span className="truncate">
                                    {data.active?.name ?? t('Project')}
                                </span>
                                {!!edited && (
                                    <span
                                        className="size-1.5 rounded-full bg-primary"
                                        title={t('Unexported edits')}
                                    />
                                )}
                                <ChevronDown />
                                {demo && (
                                    <span className="demo-examples pointer-events-none absolute top-[72px] left-0 z-50 items-center gap-2 rounded-sm border bg-popover px-3 py-2 text-xs text-popover-foreground shadow-md">
                                        <ArrowUp className="size-4 text-primary" />
                                        {t('Explore examples')}
                                    </span>
                                )}
                            </Button>
                        </Trigger>
                        <Content align="start" className="w-60">
                            <RoadFiles data={data} />
                            <Item onSelect={() => data.file.current?.click()}>
                                <FolderOpen />
                                {t('Open file or project…')}
                            </Item>
                            <Divider />
                            {!!data.folders.length && (
                                <>
                                    <Label>{t('Local projects')}</Label>
                                    {data.folders.map((item) => (
                                        <Item
                                            key={item.key}
                                            disabled={data.load.isPending}
                                            onSelect={() => data.openFolder(item)}
                                        >
                                            <FolderOpen />
                                            <span className="truncate" title={item.path}>{item.title}</span>
                                        </Item>
                                    ))}
                                    <Divider />
                                </>
                            )}
                            <Label>{t('Examples')}</Label>
                            {samples.map((s) => (
                                <Item
                                    key={s.file}
                                    disabled={data.load.isPending}
                                    onSelect={() => data.sample(s.file)}
                                >
                                    <Map />
                                    {t(s.name)}
                                </Item>
                            ))}
                            {!!data.projects.length && (
                                <>
                                    <Divider />
                                    <Label>{t('Loaded projects')}</Label>
                                </>
                            )}
                            {data.projects.map((p) => (
                                <Item
                                    key={p.project_id}
                                    onSelect={() => data.navigate(() => ui.project(p.project_id))}
                                >
                                    {p.project_id === ui.projectId ? <Check /> : <Waypoints />}
                                    <span className="min-w-0 truncate" title={p.name}>
                                        {p.name}
                                    </span>
                                    <code className="ml-auto text-muted-foreground">
                                        {data.projects.some(
                                            (candidate) =>
                                                candidate.project_id !== p.project_id &&
                                                candidate.name === p.name,
                                        ) && p.project_id.slice(0, 8) + ' · '}
                                        r{p.revision}
                                    </code>
                                    {!!data.files.edits[p.project_id] && (
                                        <span className="text-primary">{t('Not exported')}</span>
                                    )}
                                </Item>
                            ))}
                        </Content>
                    </Menu>
                    {data.welcome && <SessionMenu data={data} />}
                    {replay && (
                        <Button
                            size="sm"
                            variant="outline"
                            className="tour-restart"
                            title={tourLabel}
                            aria-label={tourLabel}
                            disabled={
                                data.load.isPending ||
                                data.create.isPending ||
                                data.road.pending ||
                                data.traffic.pending
                            }
                            onClick={() => data.navigate(replay)}
                        >
                            <RotateCcw />
                            <span>{tourLabel}</span>
                        </Button>
                    )}
                    <input
                        type="file"
                        hidden
                        ref={data.file}
                        accept=".xodr,.json,.zip"
                        onChange={(event) => {
                            const file = event.target.files?.[0]
                            event.target.value = ''
                            if (file) data.openLocal(file)
                        }}
                    />
                </div>
                <Tabs
                    activationMode="manual"
                    value={ui.mode}
                    onValueChange={(v) => {
                        const mode = modes.find((m) => m === v)
                        if (!mode || mode === ui.mode) return
                        data.navigate(() => {
                            if (mode === 'drive' || ui.mode === 'drive') ui.switchMode(mode)
                            else void reveal(() => ui.switchMode(mode))
                        })
                    }}
                >
                    <TabsList className="h-full">
                        {modes.map((mode) => {
                            const Icon = icons[mode]

                            return (
                                <Hint
                                    key={mode}
                                    label={
                                        mode === 'road'
                                            ? t('Road editing')
                                            : mode === 'traffic'
                                              ? t('Traffic planning')
                                              : mode === 'drive'
                                                ? t('Driving viewport')
                                                : t('Simulation controls')
                                    }
                                >
                                    <TabsTrigger
                                        data-tour={mode}
                                        value={mode}
                                        aria-label={t(mode)}
                                        className="capitalize"
                                    >
                                        <Icon />
                                        <span>{t(mode)}</span>
                                    </TabsTrigger>
                                </Hint>
                            )
                        })}
                    </TabsList>
                </Tabs>
                <div className="bar-actions flex items-center justify-end gap-1">
                    {demo && <DemoQuality hasView={!!data.network.data && !data.empty} />}
                    {!editor && (
                        <Hint label={soundAction}>
                            <Button
                                data-demo-sound=""
                                variant="ghost"
                                size="icon-xs"
                                aria-pressed={sound}
                                aria-label={soundAction}
                                onClick={() => setSound(!sound)}
                            >
                                {sound ? <Volume2 /> : <VolumeX />}
                            </Button>
                        </Hint>
                    )}
                    <Settings />
                    <Hint label={t('Command palette')}>
                        <Button
                            size="xs"
                            variant="outline"
                            aria-label={t('Command palette')}
                            onClick={() => ui.toggle('palette')}
                        >
                            <Search />
                            <kbd>Ctrl K</kbd>
                        </Button>
                    </Hint>
                    {!data.welcome && !data.empty && <Separator orientation="vertical" />}
                    {(
                        [
                            ['outline', PanelLeft],
                            ['drawer', PanelBottom],
                            ['inspector', PanelRight],
                        ] as const
                    ).map(([panel, Icon]) =>
                        data.empty ||
                        data.welcome ||
                        (panel === 'drawer' && ui.mode !== 'simulate') ? null : (
                            <Hint key={panel} label={t(panel)}>
                                <Button
                                    variant="ghost"
                                    size="icon-xs"
                                    aria-label={t(panel)}
                                    className="panel-toggle"
                                    aria-pressed={ui[panel]}
                                    onClick={() => ui.toggle(panel)}
                                >
                                    <Icon />
                                </Button>
                            </Hint>
                        ),
                    )}
                </div>
            </div>
            {data.welcome || data.empty ? null : ui.mode === 'traffic' ? (
                <TrafficBar data={data} />
            ) : editor ? (
                <RoadBar data={data} />
            ) : (
                <div className="bar subbar simulation-bar">
                    <div className="flex items-center gap-1">
                        <SessionMenu data={data} />
                        {ui.status === 'disconnected' && ui.sessionId ? (
                            <Button
                                size="xs"
                                variant="secondary"
                                onClick={() => ui.sessionId && data.connect(ui.sessionId)}
                            >
                                {t('Reconnect')}
                            </Button>
                        ) : (
                            <Hint label={t('New session') + ' · ' + t(defaultClock)}>
                                <Button
                                    size="xs"
                                    variant="ghost"
                                    aria-label={t('New session')}
                                    className="new-session"
                                    disabled={!data.active?.driving_lanes || data.create.isPending}
                                    onClick={() => data.create.mutate(defaultClock)}
                                >
                                    <CirclePlus />
                                    <span>{t('New session')}</span>
                                </Button>
                            </Hint>
                        )}
                    </div>
                    <Transport data={data} />
                    <div className="flex justify-end items-center gap-1.5 min-w-0">
                        <RevisionAlert data={data} />
                        {ui.role !== 'controller' && <small>{t(roleName[ui.role])}</small>}
                        {!demo && (
                            <Hint label={t('Copy driving link')}>
                                <Button
                                    variant="ghost"
                                    size="icon-xs"
                                    disabled={!ui.sessionId}
                                    aria-label={t('Copy driving link')}
                                    onClick={() => data.copyLink().catch(report)}
                                >
                                    <Link2 />
                                </Button>
                            </Hint>
                        )}
                    </div>
                </div>
            )}
        </header>
    )
}
