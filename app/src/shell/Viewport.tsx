import { ProjectModel } from '@/api/modelFiles'
import { demo } from '@/wasm/transport'
import { DemoHandoff, DemoIntro } from '@/wasm/DemoIntro'
import { useBackground } from '@/store/background'
import { downloadSize } from '@/lib/bytes'
import { useDownloads } from '@/store/downloads'
import { ProfileChart } from '@/road/ProfileChart'
import { preparingView, useLoading, usePreparation } from '@/store/loading'
import { useTranslation } from 'react-i18next'
import { diagnostic } from '@/i18n'
import { Collision } from './Interventions'
import { ViewportContextMenu } from './ContextMenu'
import { DrivePip } from './DrivePip'
import { EditorFeedback } from './Messages'
import { DriveHud } from './DriveHud'
import { Directions, DrivingRoutes } from './DrivingRoutes'
import type { Viewpoint } from '@/generated'
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { FilePlus2, Grid2x2, LocateFixed, Camera, Satellite, Keyboard, Clapperboard } from 'lucide-react'
import { CameraSequence } from '@/lib/cameraSequence'
import { CameraPlayer } from './CameraPlayer'
import { AerialOverview, MapAttribution, useProjectMap } from './AerialOverview'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { usePreferences } from '@/store/preferences'
import { currentSequence, lookAt, readouts, navigate, changeView, useCamera, setProjection } from '@/store/camera'
import { lazy, Suspense, useCallback, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { ArrowUpRight, FolderOpen, Maximize, LoaderCircle } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { useUI } from '@/store/uiStore'
import { Hint } from './Actions'
import { samples, type WorkspaceData } from './useWorkspace'

const SignalStudio = lazy(() => import('@/traffic/SignalStudio'))
const EventTimeline = lazy(() =>
    import('@/events/PlanEvents').then((m) => ({ default: m.Timeline })),
)
const NetworkCanvas = lazy(() => import('../viewport/NetworkCanvas'))
const plans = [
    'M-4 18H96M-4 43H96M21 -4V65M64 -4V65M36 65V43',
    'M-4 50C40 50 23 12 55 12H100M-4 16H18C56 16 34 47 69 47H100',
    'M-4 30H96M61 -4V64',
    'M45 -4V14M45 46V70M-4 30H29M61 30H99M29 30a16 16 0 1 0 32 0a16 16 0 1 0 -32 0',
]
function Welcome({ data }: { data: WorkspaceData }) {
    const { t } = useTranslation()
    return (
        <div className="welcome">
            <div className="flex items-center gap-2 mb-5">
                <h1 className="mr-auto">{t('Open a project')}</h1>
                <Button size="sm" variant="outline" onClick={data.newProject}>
                    <FilePlus2 />
                    {t('New project')}
                </Button>
                <Button size="sm" variant="outline" onClick={() => data.file.current?.click()}>
                    <FolderOpen />
                    {t('Open file')}
                </Button>
            </div>
            {!!data.folders.length && <h4>{t('Local projects')}</h4>}
            {data.folders.map((item) => (
                <Button
                    key={item.key}
                    variant="outline"
                    className="example"
                    disabled={data.load.isPending}
                    onClick={() => data.openFolder(item)}
                    title={item.path}
                >
                    <FolderOpen className="local-folder" />
                    <span className="min-w-0 truncate">
                        {item.title}
                        <small className="truncate">{item.description || item.path}</small>
                    </span>
                    <ArrowUpRight className="ml-auto shrink-0" />
                </Button>
            ))}
            <h4>{t('Example projects')}</h4>
            {samples.map((s, i) => (
                <Button
                    key={s.file}
                    variant="outline"
                    className="example"
                    onClick={() => data.sample(s.file)}
                >
                    <svg viewBox="0 0 90 60" aria-hidden="true" className="size-auto">
                        <g transform="rotate(-16 45 30)" fill="none" stroke="currentColor">
                            <path d={plans[i]} strokeWidth="11" opacity=".18" />
                            <path d={plans[i]} strokeWidth="1.25" strokeDasharray="4 2" />
                        </g>
                    </svg>
                    <span>
                        {s.name}
                        <small>{t(s.subtitle)}</small>
                    </span>
                    <ArrowUpRight className="ml-auto" />
                </Button>
            ))}
        </div>
    )
}

function LoadingProgress() {
    const { t } = useTranslation()
    const foreground = usePreparation()
    const loading = useLoading()
    const stream = useBackground((s) => s.current)
    const downloads = useDownloads()
    const waiting = foreground.effect
    if (preparingView(foreground) || foreground.preload) return null
    const task =
        stream?.phase === 'Packaging project' || stream?.phase === 'Downloading package'
            ? stream
            : waiting
              ? {
                    phase: waiting.phase,
                    total: 100,
                    loaded: { requested: 15, rendering: 55, submitted: 85 }[waiting.stage],
                }
              : loading.owner
                ? loading
                : stream
    if (!task) return null
    const { phase, loaded, total } = task
    const detail =
        phase === 'Downloading package'
            ? downloadSize(loaded, total)
            : task === loading && downloads.pending
              ? downloadSize(downloads.received, downloads.total)
              : !waiting && total > 1
                ? loaded + ' / ' + total
                : ''
    return (
        <div
            className="background-progress pointer-events-none w-full overflow-hidden rounded-sm border bg-background/90 shadow-sm text-[11px] tabular-nums text-foreground"
            role="progressbar"
            aria-label={t(phase)}
            aria-valuenow={total ? loaded : undefined}
            aria-valuemax={total || undefined}
        >
            <div className="flex items-center justify-between gap-1 px-2 py-1">
                <span className="truncate">{t(phase)}</span>
                {detail && <span className="shrink-0 text-muted-foreground">{detail}</span>}
            </div>
            <div className="h-0.5 bg-muted">
                <div
                    className={
                        total
                            ? 'h-full origin-left bg-primary transition-transform'
                            : 'package-progress h-full w-1/3 bg-primary'
                    }
                    style={
                        total ? { transform: `scaleX(${Math.min(loaded / total, 1)})` } : undefined
                    }
                />
            </div>
        </div>
    )
}
export function Viewport({ data }: { data: WorkspaceData }) {
    const { t } = useTranslation()
    const { projectId, mode, runId, entityId, egoEntityId, role } = useUI()
    const { guide } = data
    const navigating =
        mode === 'drive' &&
        guide &&
        guide.runId === runId &&
        (entityId ?? egoEntityId) === guide.vehicle
    const drivePip = usePreferences((s) => s.drivePip)
    const viewportRef = useRef<HTMLDivElement>(null)
    const [tourRun, setTourRun] = useState<string>()
    const dismissTour = useCallback(() => setTourRun(undefined), [])
    const view = data.empty ? undefined : data.network.data
    const name = data.active?.name
    const projectModel = useMemo(
        () => (name ? new ProjectModel(name, projectId) : undefined),
        [name, projectId],
    )
    const city = usePreferences((s) => s.city && s.scenery === 'project')
    const opening = useCamera((s) => s.projection !== '2d')
    const start3D =
        city &&
        opening &&
        (mode === 'drive' || (mode === 'simulate' && !!data.active?.viewpoints?.length))
    useLayoutEffect(() => {
        if (start3D) return projectModel?.prefetch()
    }, [start3D, projectModel])
    const basemap = useProjectMap(name)
    const satellite = usePreferences((s) => s.satellite)
    const aerial = satellite ? basemap : undefined
    const { edit, preview, pick } = data.traffic.walk
    const walking = mode === 'traffic' && edit
    const route = walking
        ? preview.data?.points
        : data.traffic.flow
          ? data.traffic.preview.data?.points
          : undefined
    const preparing = usePreparation(preparingView)
    const busy =
        data.network.isFetching ||
        data.load.isPending ||
        data.create.isPending ||
        (data.projects.length === 0 && data.health.isLoading)
    return (
        <div className="viewport" ref={viewportRef}>
            {projectId || view || data.network.isFetching ? (
                <Suspense fallback={<div />}>
                    <NetworkCanvas
                        projectModel={projectModel}
                        aerial={aerial}
                        editor={mode === 'road' ? data.road : undefined}
                        view={view}
                        points={walking && walking.picking ? undefined : route}
                        walk={
                            walking &&
                            (walking.picking ||
                                !route?.length ||
                                walking.draft.pickup ||
                                walking.draft.dropoff)
                                ? {
                                      pick: walking.picking ? pick : undefined,
                                      start: walking.draft.start,
                                      destination: walking.draft.destination,
                                      pickup: walking.draft.pickup,
                                      dropoff: walking.draft.dropoff,
                                      showRoute: !!route?.length && !walking.picking,
                                  }
                                : undefined
                        }
                    />
                </Suspense>
            ) : (
                <div />
            )}
            {mode === 'traffic' &&
                data.traffic.junction == null &&
                (data.traffic.event || !!data.traffic.plan?.events.length) && (
                    <Suspense fallback={null}>
                        <EventTimeline data={data} />
                    </Suspense>
                )}
            {mode === 'traffic' &&
                data.traffic.junction != null &&
                data.traffic.state?.timings[data.traffic.junction] && (
                    <Suspense fallback={null}>
                        <SignalStudio
                            key={data.active?.project_id + ':' + data.traffic.junction}
                            data={data}
                            id={data.traffic.junction}
                            timing={data.traffic.state.timings[data.traffic.junction]}
                        />
                    </Suspense>
                )}
            {mode === 'road' && data.road.profileOpen && data.road.tool === 'select' && (
                <ProfileChart
                    key={data.road.road?.id + ':' + data.road.state?.revision}
                    editor={data.road}
                    large
                />
            )}
            <MirrorFrame />
            <div className="scene-corner pointer-events-none absolute top-3 flex flex-col gap-2">
                {navigating && view && <Directions key={guide.runId} run={guide} view={view} />}
                <LoadingProgress />
            </div>
            {demo && <DemoIntro data={data} onFinish={setTourRun} />}
            <Preparation />
            {aerial && view && <MapAttribution map={aerial} />}
            <AerialOverview
                key={projectId}
                view={view}
                map={aerial}
                title={data.active?.name ? t(data.active.name) : undefined}
                target={data.openingView?.target}
            />
            {busy ? (
                !preparing &&
                !data.pack && (
                    <LoaderCircle className="absolute top-1/2 left-1/2 animate-spin text-primary" />
                )
            ) : data.network.error ? (
                <div className="overlay flex items-center gap-2 bg-background p-3" role="alert">
                    <p>{diagnostic(data.network.error)}</p>
                    <Button size="xs" variant="outline" onClick={() => data.network.refetch()}>
                        {t('Retry')}
                    </Button>
                </div>
            ) : !projectId ? (
                <Welcome data={data} />
            ) : data.empty ? (
                <div className="absolute top-1/2 left-1/2 -translate-1/2 border bg-background/95 p-5 text-center shadow-sm">
                    <p className="mb-3 text-sm">{t('No roads yet')}</p>
                    <Button size="sm" onClick={data.road.startDrawing}>
                        {t('Draw a road first')}
                        <ArrowUpRight />
                    </Button>
                </div>
            ) : !data.active && !view ? (
                <p className="overlay">{t('Project unavailable on server')}</p>
            ) : null}
            {view && !data.empty && (
                <div className="viewport-controls">
                    <EditorFeedback />
                    <ViewTools
                        hasBasemap={!!basemap}
                        editor={mode === 'road' ? data.road : undefined}
                        viewpoints={data.active?.viewpoints}
                        openingView={data.openingView}
                        routes={
                            data.active?.has_drive_guides &&
                            role !== 'observer' &&
                            (mode === 'simulate' || mode === 'drive') && (
                                <DrivingRoutes data={data} />
                            )
                        }
                    />
                    {mode === 'drive' && <DriveHud data={data} guided={navigating} />}
                    {demo && tourRun && (
                        <DemoHandoff data={data} run={tourRun} dismiss={dismissTour} />
                    )}
                </div>
            )}
            {view && (mode === 'simulate' || mode === 'drive') && <Collision data={data} />}
            {view && !data.empty && mode === 'drive' && drivePip && <DrivePip view={view} />}
            <ViewportContextMenu containerRef={viewportRef} data={data} view={view} />
        </div>
    )
}
function MirrorFrame() {
    return (
        <div
            className="mirrors"
            aria-hidden
            ref={(el) => {
                readouts.mirror = el
            }}
        >
            <div className="mirror-frame center" />
            <div className="mirror-frame wing left" />
            <div className="mirror-frame wing right" />
        </div>
    )
}

function goToViewpoint({ eye, target, name, shots }: Viewpoint) {
    setProjection('3d')
    lookAt(eye, target, shots?.length ? new CameraSequence(name, shots) : undefined)
}

function CameraMenu({ items, label, icon }: {
    items: Viewpoint[]
    label: string
    icon: React.ReactNode
}) {
    return (
        <DropdownMenu>
            <DropdownMenuTrigger asChild>
                <Button variant="ghost" size="xs" aria-label={label}>
                    {icon}
                    <span className="hidden sm:inline">{label}</span>
                </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" side="top">
                {items.map((v) => (
                    <DropdownMenuItem key={v.name} onSelect={() => goToViewpoint(v)}>
                        {v.name}
                    </DropdownMenuItem>
                ))}
            </DropdownMenuContent>
        </DropdownMenu>
    )
}

function ViewTools({
    editor,
    viewpoints,
    openingView,
    routes,
    hasBasemap,
}: {
    hasBasemap: boolean
    editor?: WorkspaceData['road']
    viewpoints?: Viewpoint[]
    openingView?: Viewpoint
    routes?: React.ReactNode
}) {
    const { t } = useTranslation()
    const showScale = usePreferences((s) => s.scale)
    const satellite = usePreferences((s) => s.satellite)
    const { view, street, projection } = useCamera()
    const follow = view === 'chase' || view === 'hood'
    const { entityId, junctionId, mode, egoEntityId } = useUI()
    const { projectId, sessionId } = useUI()
    // Only select the opening view on a fresh simulation. Keep an operator's
    // manual camera intact across data refreshes, selection and plan edits.
    const views = viewpoints?.filter((v) => !v.shots?.length)
    const scripts = viewpoints?.filter((v) => v.shots?.length)
    const sequence = useCamera(currentSequence)
    useLayoutEffect(() => {
        const camera = useCamera.getState()
        if (
            openingView &&
            mode === 'simulate' &&
            camera.projection === 'auto' &&
            camera.view === 'perspective' &&
            !camera.target
        ) {
            goToViewpoint(openingView)
        }
    }, [mode, projectId, sessionId, openingView])
    if (follow && mode === 'drive' && (egoEntityId != null || entityId != null)) return null
    return (
        <>
            <div
                className="map-scale"
                hidden={!showScale}
                ref={(el) => {
                    readouts.scale = el
                }}
            />
            {view === 'fly' && (
                <span className="rounded border bg-background/95 px-2 py-1 text-xs shadow-sm" role="status">
                    {t('Fly keys')}
                </span>
            )}
            {sequence && <CameraPlayer sequence={sequence} />}
            <div className="view-tools">
                <Hint label={t('Reset north')}>
                    <Button
                        variant="ghost"
                        size="icon-xs"
                        aria-label={t('Reset north')}
                        onClick={() => navigate('north')}
                    >
                        <svg
                            ref={(el) => {
                                readouts.needle = el
                            }}
                            className="needle"
                            viewBox="0 0 20 20"
                            aria-hidden="true"
                        >
                            <path d="M10 0 15 12 10 10 5 12Z" fill="#ee5952" />
                            <path d="M10 20 15 12 10 10 5 12Z" fill="currentColor" />
                        </svg>
                    </Button>
                </Hint>
                <ToggleGroup
                    aria-label={t('View')}
                    type="single"
                    value={projection}
                    onValueChange={(v) => {
                        if (v === 'auto' || v === '2d' || v === '3d') setProjection(v)
                    }}
                >
                    <ToggleGroupItem value="auto" aria-label={t('Auto')}>
                        <span className={'layer-dot ' + (street ? 'street' : 'map')} />
                        {t('Auto')}
                    </ToggleGroupItem>
                    <ToggleGroupItem value="2d" title={t('Map')}>
                        2D
                    </ToggleGroupItem>
                    <ToggleGroupItem value="3d" title={t('3D street')}>
                        3D
                    </ToggleGroupItem>
                </ToggleGroup>
                {mode !== 'drive' && street && (
                    <Hint label={t('Fly keys')}>
                        <Button size="xs" variant="ghost" aria-pressed={view === 'fly'}
                            aria-label={t('Fly camera')}
                            onClick={() => changeView(view === 'fly' ? 'perspective' : 'fly')}>
                            <Keyboard />
                            <span className="hidden sm:inline">{t('Fly camera')}</span>
                        </Button>
                    </Hint>
                )}
                {hasBasemap && !street && !follow && (
                    <Hint label={t('Satellite basemap')}>
                        <Button
                            variant="ghost"
                            size="icon-xs"
                            aria-label={t('Satellite basemap')}
                            aria-pressed={satellite}
                            onClick={() => usePreferences.setState({ satellite: !satellite })}
                        >
                            <Satellite />
                        </Button>
                    </Hint>
                )}
                {!follow && projection === '2d' && (
                    <Hint label={t('Lock orthographic projection')}>
                        <Button
                            variant="ghost"
                            size="icon-xs"
                            aria-label={t('Lock orthographic projection')}
                            aria-pressed={view === 'ortho'}
                            onClick={() => changeView(view === 'ortho' ? 'perspective' : 'ortho')}
                        >
                            <Grid2x2 />
                        </Button>
                    </Hint>
                )}
                {routes}
                {!follow && !!scripts?.length && (
                    <CameraMenu items={scripts} label={t('Camera sequences')} icon={<Clapperboard />} />
                )}
                {!follow && !!views?.length && (
                    <CameraMenu items={views} label={t('Camera views')} icon={<Camera />} />
                )}
                <Hint label={t('Fit network')}>
                    <Button
                        variant="ghost"
                        size="icon-xs"
                        aria-label={t('Fit network')}
                        onClick={() => navigate('fit')}
                    >
                        <Maximize />
                    </Button>
                </Hint>
                <Hint label={t('Focus selection')}>
                    <Button
                        variant="ghost"
                        size="icon-xs"
                        aria-label={t('Focus selection')}
                        disabled={
                            !editor?.road && entityId === undefined && junctionId === undefined
                        }
                        onClick={() =>
                            editor?.road ? editor.pick(editor.road, true) : navigate('focus')
                        }
                    >
                        <LocateFixed />
                    </Button>
                </Hint>
            </div>
        </>
    )
}

function Preparation() {
    const { t } = useTranslation()
    const preparation = usePreparation()
    const { phase, progress } = preparation.weather ?? preparation
    const active = preparingView(preparation)
    const waiting = useUI((s) => s.waitingForView && !s.paused && !s.faulted)
    const { received, total, pending } = useDownloads()
    const assets = phase === 'Loading materials and trees'
    const downloading =
        pending > 0 &&
        (assets ||
            phase === 'Loading 3D assets' ||
            phase === 'Loading project model' ||
            phase === 'Building city layout')
    const fraction = total ? Math.min(received / total, 1) : pending ? 0 : 1
    const switching = !preparation.weather && preparation.switching
    const percent = switching
        ? switching === 'starting'
            ? 8
            : switching === 'presenting'
              ? 95
              : 32 + Math.floor(fraction * 48)
        : preparation.weather && preparation.active
          ? 83 + Math.floor(progress * 0.16)
          : assets
            ? 39 + Math.floor(fraction * 23)
            : progress
    const label = switching
        ? 'Switching graphics quality'
        : assets
          ? fraction === 1
              ? 'Processing materials'
              : 'Downloading scene assets'
          : phase
    return (
        <div
            aria-hidden={!active}
            className={`pointer-events-none absolute inset-0 z-20 grid place-items-center bg-background/20 transition-opacity duration-200 ${active ? 'opacity-100' : 'opacity-0'}`}
        >
            <div
                role="status"
                className="w-72 border bg-popover/95 px-4 py-3 text-xs font-medium shadow-sm"
            >
                <div className="flex items-center justify-between">
                    {t(label)}
                    <LoaderCircle
                        className={
                            active
                                ? 'size-3 animate-spin text-muted-foreground'
                                : 'size-3 text-muted-foreground'
                        }
                    />
                </div>
                <div className="mt-2 flex justify-between font-mono text-[11px] text-muted-foreground">
                    <span>{downloading ? downloadSize(received, total) : ''}</span>
                    <span>
                        {t('Overall progress')} {percent}%
                    </span>
                </div>
                <div className="mt-1 mb-2 h-1 overflow-hidden bg-muted">
                    <div
                        className="h-full origin-left bg-primary transition-transform duration-200"
                        role="progressbar"
                        aria-label={t(label)}
                        aria-valuenow={percent}
                        style={{ transform: `scaleX(${active ? percent / 100 : 1})` }}
                    />
                </div>
                {waiting && (
                    <p className="mt-1 text-[11px] text-muted-foreground">
                        {t('Resume when ready')}
                    </p>
                )}
                {active && (
                    <button
                        className="pointer-events-auto mt-2 text-[11px] text-primary hover:underline"
                        onClick={() =>
                            preparation.weather
                                ? usePreferences.setState({ enhancedWeather: false })
                                : setProjection('2d')
                        }
                    >
                        {preparation.weather ? t('Use standard weather') : t('Return to 2D')}
                    </button>
                )}
            </div>
        </div>
    )
}
