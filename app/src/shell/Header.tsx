import { useTranslation } from 'react-i18next'
import { i18n, changeLanguage } from '@/i18n'
import { useTheme } from '@/store/theme'
import { useState } from 'react'
import {
    Moon,
    Sun,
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
    TrafficCone,
    Check,
    MonitorPlay,
} from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs'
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
    DialogDescription,
    DialogTitle,
} from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Separator } from '@/components/ui/separator'
import { modes, roles, useUI } from '@/store/uiStore'
import { Hint } from './Actions'
import { report, roleName, samples, useFrameInfo, type WorkspaceData } from './useWorkspace'

const icons = { road: Route, traffic: TrafficCone, simulate: MonitorPlay, drive: CarFront }

function Clock() {
    const frame = useFrameInfo()
    const ms = Math.round((frame?.sim_time ?? 0) * 1000)
    return (
        <time>
            {[Math.floor(ms / 3600000), Math.floor(ms / 60000) % 60, Math.floor(ms / 1000) % 60]
                .map((n) => String(n).padStart(2, '0'))
                .join(':')}
            <span>.{String(ms % 1000).padStart(3, '0')}</span>
        </time>
    )
}

function Transport({ data }: { data: WorkspaceData }) {
    const { t } = useTranslation()
    const { clock, faulted, role, status, paused } = useUI()
    const [busy, setBusy] = useState(false)
    const disabled = status !== 'connected' || role === 'observer' || busy
    const actions = [
        {
            icon: paused ? Play : Pause,
            name: paused ? t('Play') : t('Pause'),
            blocked: faulted || clock !== 'realtime',
            action: () => data.client.setPaused(!paused),
        },
        {
            icon: StepForward,
            name: t('Step'),
            blocked: faulted || clock !== 'lockstep',
            action: () => data.client.step(),
        },
        { icon: RotateCcw, name: t('Reset'), blocked: false, action: () => data.client.reset() },
    ]
    return (
        <div className="transport flex items-center gap-1">
            {actions.map(({ name, icon: Icon, blocked, action }) => (
                <Hint key={name} label={name}>
                    <span>
                        <Button
                            size="icon-xs"
                            variant="ghost"
                            aria-label={name}
                            disabled={blocked || disabled}
                            onClick={() => {
                                setBusy(true)
                                action()
                                    .catch(report)
                                    .finally(() => setBusy(false))
                            }}
                        >
                            <Icon />
                        </Button>
                    </span>
                </Hint>
            ))}
            <Clock />
        </div>
    )
}

function SessionMenu({ data }: { data: WorkspaceData }) {
    const { t } = useTranslation()
    const { sessionId, clock, status } = useUI()
    const [open, setOpen] = useState(false)
    const [id, setId] = useState('')
    return (
        <>
            <Menu>
                <Trigger asChild>
                    <Button variant="ghost" size="xs" aria-label={t('Session menu')}>
                        <Radio className={status === 'connected' ? 'text-primary' : ''} />
                        {sessionId ? (
                            <span>
                                {clock === 'realtime'
                                    ? t('Realtime')
                                    : clock
                                      ? t('Lockstep')
                                      : t('Session')}{' '}
                                · {sessionId.slice(0, 8)}
                            </span>
                        ) : (
                            t('Sessions')
                        )}
                        <ChevronDown />
                    </Button>
                </Trigger>
                <Content align="start" className="w-64">
                    <Item
                        disabled={!data.active || data.create.isPending}
                        onSelect={() => data.create.mutate('realtime')}
                    >
                        <Play />
                        {t('New realtime session')}
                    </Item>
                    <Item
                        disabled={!data.active || data.create.isPending}
                        onSelect={() => data.create.mutate('lockstep')}
                    >
                        <StepForward />
                        {t('New lockstep session')}
                    </Item>
                    <Item onSelect={() => setOpen(true)}>
                        <ArrowRightLeft />
                        {t('Connect by ID…')}
                    </Item>
                    {data.sessions.length > 0 && (
                        <>
                            <Divider />
                            <Label>{t('Shared sessions')}</Label>
                        </>
                    )}
                    {data.sessions.map((s) => (
                        <Item
                            key={s.session_id}
                            onSelect={() => {
                                if (s.session_id !== sessionId || status !== 'connected')
                                    data.connect(s.session_id)
                            }}
                        >
                            {s.session_id === sessionId ? <Check /> : <Radio />}
                            <span className="truncate">
                                {data.projects.find((p) => p.project_id === s.project_id)?.name ??
                                    t('Session')}
                            </span>
                            <span className="ml-auto font-mono text-xs">
                                {s.session_id.slice(0, 8)}
                            </span>
                        </Item>
                    ))}
                    {sessionId && (
                        <>
                            <Divider />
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

export function Header({ data }: { data: WorkspaceData }) {
    const { t } = useTranslation()
    const ui = useUI()
    const { theme, toggle } = useTheme()
    const editor = ui.mode === 'road' || ui.mode === 'traffic'
    const next = theme === 'dark' ? t('Light theme') : t('Dark theme')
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
                    </span>
                    <Separator orientation="vertical" />
                    <Menu>
                        <Trigger asChild>
                            <Button
                                variant="ghost"
                                size="sm"
                                aria-label={t('Project menu')}
                                className="min-w-0 max-w-52"
                            >
                                <FolderOpen />
                                <span className="truncate">
                                    {data.active?.name ?? t('Project')}
                                </span>
                                <ChevronDown />
                            </Button>
                        </Trigger>
                        <Content align="start" className="w-60">
                            <Item onSelect={() => data.file.current?.click()}>
                                <FolderOpen />
                                {t('Open local file…')}
                            </Item>
                            <Divider />
                            <Label>{t('Examples')}</Label>
                            {samples.map((s) => (
                                <Item
                                    key={s.file}
                                    disabled={data.load.isPending}
                                    onSelect={() => data.sample(s.file)}
                                >
                                    <Map />
                                    {s.name}
                                </Item>
                            ))}
                            {!!data.projects.length && (
                                <>
                                    <Divider />
                                    <Label>{t('Loaded projects')}</Label>
                                </>
                            )}
                            {data.projects.map((p) => (
                                <Item key={p.project_id} onSelect={() => ui.project(p.project_id)}>
                                    <Waypoints />
                                    {p.name}
                                </Item>
                            ))}
                        </Content>
                    </Menu>
                    <input
                        type="file"
                        hidden
                        ref={data.file}
                        accept=".xodr,.json"
                        onChange={(event) => {
                            const file = event.target.files?.[0]
                            event.target.value = ''
                            if (file) data.openLocal(file).catch(report)
                        }}
                    />
                </div>
                <Tabs
                    value={ui.mode}
                    onValueChange={(v) => {
                        const mode = modes.find((m) => m === v)
                        if (mode) ui.switchMode(mode)
                    }}
                >
                    <TabsList className="h-full">
                        {modes.map((mode) => {
                            const Icon = icons[mode]
                            const future = mode === 'road' || mode === 'traffic'
                            return (
                                <Hint
                                    key={mode}
                                    label={
                                        future
                                            ? t('View only · Editing planned')
                                            : mode === 'drive'
                                              ? t('Driving viewport')
                                              : t('Simulation controls')
                                    }
                                >
                                    <TabsTrigger value={mode} className="capitalize">
                                        <Icon />
                                        {t(mode)}
                                    </TabsTrigger>
                                </Hint>
                            )
                        })}
                    </TabsList>
                </Tabs>
                <div className="flex items-center justify-end gap-1">
                    <Hint label={next}>
                        <Button size="icon-xs" variant="ghost" aria-label={next} onClick={toggle}>
                            {theme === 'dark' ? <Sun /> : <Moon />}
                        </Button>
                    </Hint>
                    <Hint label={t('Language')}>
                        <Button variant="ghost" size="xs" onClick={changeLanguage}>
                            {i18n.language === 'zh' ? 'EN' : '中文'}
                        </Button>
                    </Hint>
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
                    <Separator orientation="vertical" />
                    {(
                        [
                            ['outline', PanelLeft],
                            ['drawer', PanelBottom],
                            ['inspector', PanelRight],
                        ] as const
                    ).map(([panel, Icon]) =>
                        panel === 'drawer' && ui.mode !== 'simulate' ? null : (
                            <Hint key={panel} label={t(panel)}>
                                <Button
                                    variant="ghost"
                                    size="icon-xs"
                                    aria-label={t(panel)}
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
            {editor ? (
                <div className="bar subbar">
                    <div className="flex items-center gap-2">
                        {ui.mode === 'road' ? <Route size={15} /> : <TrafficCone size={15} />}
                        {ui.mode === 'road' ? t('Road network') : t('Traffic planning')}
                        <Separator orientation="vertical" />
                        <span className="text-muted-foreground">{t('View only')}</span>
                    </div>
                </div>
            ) : (
                <div className="bar subbar">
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
                            <Hint label={t('Create a realtime session')}>
                                <Button
                                    size="xs"
                                    variant="ghost"
                                    disabled={!data.active || data.create.isPending}
                                    onClick={() => data.create.mutate('realtime')}
                                >
                                    <CirclePlus />
                                    {t('New session')}
                                </Button>
                            </Hint>
                        )}
                    </div>
                    <Transport data={data} />
                    <div className="flex justify-end items-center gap-1">
                        <Menu>
                            <Trigger asChild>
                                <Button variant="ghost" size="xs" aria-label={t('Session role')}>
                                    {t(roleName[ui.role])}
                                    <ChevronDown />
                                </Button>
                            </Trigger>
                            <Content align="end">
                                {roles.map((r) => (
                                    <Item key={r} onSelect={() => useUI.setState({ role: r })}>
                                        {r === ui.role && <Check />}
                                        {t(roleName[r])}
                                    </Item>
                                ))}
                                {ui.role === 'critical_driver' && (
                                    <Label>{t('Disconnecting freezes this session.')}</Label>
                                )}
                            </Content>
                        </Menu>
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
                    </div>
                </div>
            )}
        </header>
    )
}
