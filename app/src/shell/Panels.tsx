import type { EntitySnapshot } from '@/generated'
import { motorcycle, finishes, useFleet, vehicleModel } from '@/store/actorAssets'
import {
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue,
} from '@/components/ui/select'
import { demo } from '@/wasm/transport'
import { WaitChain } from '@/simulation/WaitChain'
import { notify, report } from '@/store/notices'
import { StatusMessages } from './Messages'
import { lazy, Suspense } from 'react'
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { observedActor } from '@/viewport/pose'
import { useTranslation } from 'react-i18next'
import { Signals, Takeover } from './Interventions'
import { navigate, useCamera, selectEntity, selectJunction } from '@/store/camera'
import { signalIndex } from '@/lib/signals'
import { workshopLivery } from '@/lib/streetFiles'
import { useEffect, useState, useRef, type ReactNode } from 'react'
import { useVirtualizer } from '@tanstack/react-virtual'
import {
    Bike,
    Motorbike,
    Car,
    CloudSun,
    Activity,
    Gpu,
    ListChecks,
    SlidersHorizontal,
    Copy,
    Footprints,
    Folder,
    MapPin,
    Play,
    Radio,
    Scan,
    TrafficCone,
    Waypoints,
} from 'lucide-react'
import { Button } from '@/components/ui/button'
import { ClosePanel, OutlineFilter, PanelTitle, Section } from './PanelTools'
import { useBackend } from '@/store/preferences'
import { ScrollArea } from '@/components/ui/scroll-area'
import { useUI } from '@/store/uiStore'
import { Hint } from './Actions'
import { useFrameInfo, type WorkspaceData } from './useWorkspace'

const entityNames = {
    EgoVehicle: 'Ego vehicle',
    BackgroundVehicle: 'Vehicle',
    Pedestrian: 'Pedestrian',
    Cyclist: 'Cyclist',
}
const controlNames = {
    CoreRuleCruise: 'Rule cruise',
    ExternalControl: 'Driver input',
    ExternalPhysics: 'External physics',
}
const symbols = { EgoVehicle: Car, BackgroundVehicle: Car, Pedestrian: Footprints, Cyclist: Bike }

const symbol = (e: EntitySnapshot) => motorcycle(e.vehicle_body) ? Motorbike : symbols[e.kind]
const participant = (e: EntitySnapshot) => e.kind === 'EgoVehicle' ? entityNames.EgoVehicle :
    e.rider?.kind ?? e.vehicle_model ?? e.vehicle_body ?? entityNames[e.kind]

const groups = [
    ['Vehicles', Car],
    ['Cyclists', Bike],
    ['Pedestrians', Footprints],
] as const
type Group = (typeof groups)[number][0]
const entityGroup = (entity: EntitySnapshot): Group =>
    entity.kind === 'Pedestrian' ? 'Pedestrians' : entity.kind === 'Cyclist' ? 'Cyclists' : 'Vehicles'

function Entities({ filter }: { filter: string }) {
    const { t } = useTranslation()
    const frame = useFrameInfo()
    const { entityId, selected } = useUI()
    const [group, setGroup] = useState<Group>()
    const counts = { Vehicles: 0, Cyclists: 0, Pedestrians: 0 }
    const entities = (frame?.snapshot.entities ?? []).filter((e) => {
        if (filter && !`${t(entityNames[e.kind])} #${e.id} ${t(participant(e))} #${e.id}`
            .toLowerCase().includes(filter)) return false
        const key = entityGroup(e)
        counts[key]++
        return !group || key === group
    })
    const ref = useRef<HTMLDivElement>(null)
    const list = useVirtualizer({
        count: entities.length,
        getScrollElement: () => ref.current,
        estimateSize: () => 26,
        overscan: 6,
    })
    const index = selected === 'entity' ? entities.findIndex((e) => e.id === entityId) : -1
    useEffect(() => {
        if (index >= 0) list.scrollToIndex(index, { align: 'auto' })
    }, [index, entityId, list])
    return (
        <div className="entities">
            <div className="section-label">
                <Scan />
                {t('Participants')}
                <span>{entities.length}</span>
            </div>
            {frame && (
                <div className="participant-filter" role="group" aria-label={t('Participants')}>
                    {groups.map(([name, Icon]) => (
                        <Hint key={name} label={t(name)}>
                            <Button
                                variant="ghost"
                                size="xs"
                                aria-label={t(name)}
                                aria-pressed={group === name}
                                onClick={() => setGroup(group === name ? undefined : name)}
                            >
                                <Icon /> {counts[name]}
                            </Button>
                        </Hint>
                    ))}
                </div>
            )}
            <div ref={ref} className="overflow-auto flex-1">
                {!entities.length && (
                    <div className="empty">{frame ? t('No matches') : t('No active session')}</div>
                )}
                <div className="relative" style={{ height: list.getTotalSize() }}>
                    {list.getVirtualItems().map((row) => {
                        const e = entities[row.index]
                        const Icon = symbol(e)
                        return (
                            <Button
                                key={e.id}
                                size="xs"
                                variant="ghost"
                                className="tree absolute top-0 left-0"
                                style={{ transform: `translateY(${row.start}px)` }}
                                aria-pressed={selected === 'entity' && e.id === entityId}
                                onClick={() => selectEntity(e.id)}
                                onDoubleClick={() => navigate('focus')}
                            >
                                <Icon />
                                <span className="truncate">{t(participant(e))}</span>
                                <code>#{e.id}</code>
                            </Button>
                        )
                    })}
                </div>
            </div>
        </div>
    )
}

export function Outline({ data }: { data: WorkspaceData }) {
    const { t } = useTranslation()
    const ui = useUI()
    const [filter, setFilter] = useState('')
    const q = filter.toLowerCase().trim()
    const projects = data.projects.filter((p) => p.name.toLowerCase().includes(q))
    const sessions = data.sessions.filter((s) => {
        const projectName = data.projects.find((p) => p.project_id === s.project_id)?.name ?? ''
        return (
            s.session_id.includes(q) ||
            t(s.mode).toLowerCase().includes(q) ||
            projectName.toLowerCase().includes(q) ||
            data.launches.get(s.session_id)?.toLowerCase().includes(q)
        )
    })
    const editor = ui.mode === 'road' || ui.mode === 'traffic'
    const n = data.network.data
    const junctions = Object.keys(data.network.data?.junction_centers ?? {}).filter((id) =>
        (t('Junction').toLowerCase() + ' ' + id).includes(q),
    )
    return (
        <aside>
            <PanelTitle panel="outline" title={t('Outline')} />
            <OutlineFilter label={t('Filter outline')} value={filter} onChange={setFilter} />
            <div className={editor ? 'overflow-auto flex-1' : 'overflow-auto max-h-[48%]'}>
                {editor && (
                    <Section label={t('Projects')} count={projects.length} showEmpty>
                        {projects.map((p) => (
                            <Button
                                key={p.project_id}
                                variant="ghost"
                                size="xs"
                                className="tree"
                                aria-pressed={
                                    ui.projectId === p.project_id && ui.selected === 'project'
                                }
                                onClick={() => ui.project(p.project_id)}
                            >
                                <Folder />
                                <span className="truncate">{p.name}</span>
                            </Button>
                        ))}
                    </Section>
                )}
                {editor && n && data.active && (
                    <div className="static-summary">
                        <h4>{t('Network')}</h4>
                        <Property label={t('Driving lanes')} value={data.active.driving_lanes} />
                        <Property label={t('Sidewalks')} value={n.sidewalks.length} />
                        <Property label={t('Crosswalks')} value={n.crosswalks.length} />
                    </div>
                )}
                {!editor && (
                    <Section label={t('Sessions')} count={sessions.length} showEmpty>
                        {sessions.map((s, idx) => {
                            const projName = data.projects.find(
                                (p) => p.project_id === s.project_id,
                            )?.name
                            const foreign = !!ui.projectId && s.project_id !== ui.projectId
                            const launch = data.launches.get(s.session_id)
                            const headline = launch
                                ? foreign && projName
                                    ? `${projName} · ${launch}`
                                    : launch
                                : foreign && projName
                                  ? projName
                                  : undefined
                            const badge =
                                sessions.length > 1 ? `#${idx + 1}` : `r${s.revision}`
                            return (
                                <Button
                                    key={s.session_id}
                                    variant="ghost"
                                    size="xs"
                                    className="tree"
                                    aria-pressed={
                                        ui.sessionId === s.session_id && ui.selected === 'session'
                                    }
                                    onClick={() =>
                                        ui.sessionId === s.session_id
                                            ? useUI.setState({
                                                  selected: 'session',
                                                  entityId: undefined,
                                                  junctionId: undefined,
                                              })
                                            : data.connect(s.session_id)
                                    }
                                >
                                    <Radio
                                        className={
                                            s.session_id === ui.sessionId ? 'text-primary' : ''
                                        }
                                    />
                                    {headline ? (
                                        <span className="session-source" title={headline}>
                                            <span className="truncate">{headline}</span>
                                            <small>
                                                {t(s.mode)}
                                                <code>{badge}</code>
                                            </small>
                                        </span>
                                    ) : (
                                        <>
                                            <span className="capitalize">{t(s.mode)}</span>
                                            <code>{badge}</code>
                                        </>
                                    )}
                                </Button>
                            )
                        })}
                    </Section>
                )}
                {data.active && (
                    <Section
                        key={ui.mode + Boolean(q)}
                        label={t('Junctions')}
                        count={junctions.length}
                        expanded={editor || !!q}
                        showEmpty
                    >
                        {junctions.map((id) => (
                            <Button
                                key={id}
                                variant="ghost"
                                size="xs"
                                className="tree"
                                aria-pressed={
                                    ui.selected === 'junction' && ui.junctionId === Number(id)
                                }
                                onClick={() => selectJunction(Number(id))}
                                onDoubleClick={() => navigate('focus')}
                            >
                                <MapPin />
                                {t('Junction')} {id}
                            </Button>
                        ))}
                    </Section>
                )}
            </div>
            {!editor && <Entities filter={q} />}
        </aside>
    )
}

const vehicleNames: Record<string, string> = {
    volkswagen_passat_b5: 'VW Passat B5',
    audietron: 'Audi e-tron',
    toyotaprius: 'Toyota Prius',
    bmwgrantourer: 'BMW Gran Tourer',
    audia2: 'Audi A2',
    citroenc3: 'Citroën C3',
    nissanmicra: 'Nissan Micra',
    'family-sedan': 'Sedan',
    hatchback: 'Hatchback',
    suv: 'SUV',
}

function PaintPicker() {
    const { t } = useTranslation()
    const paint = useFleet((state) => state.paint)
    return (
        <div className="flex items-center justify-between my-1">
            <span className="text-muted-foreground">{t('Car paint')}</span>
            <div className="flex" role="group" aria-label={t('Car paint')}>
                {finishes.map(([name, color], index) => (
                    <Hint key={name} label={t(name)}>
                        <Button
                            size="icon-xs"
                            variant="ghost"
                            className="size-5 group"
                            aria-label={t(name)}
                            aria-pressed={paint === index}
                            onClick={() => useFleet.setState({ paint: index })}
                        >
                            <span
                                className="size-3 rounded-[2px] border border-black/15 group-aria-pressed:ring-1 group-aria-pressed:ring-foreground group-aria-pressed:ring-offset-1 group-aria-pressed:ring-offset-background"
                                style={{ background: color }}
                            />
                        </Button>
                    </Hint>
                ))}
            </div>
        </div>
    )
}

function VehicleAppearance({ id, ego }: { id: number; ego: boolean }) {
    const { t } = useTranslation()
    const { vehicles, preferred, detail } = useFleet()
    const choices = detail ? [detail, ...vehicles] : vehicles
    if (!vehicles.length) return null
    const name = (path: string) => {
        const key = path.slice(path.lastIndexOf('/') + 1, -4)
        return path.startsWith('assets/cc0/') ? t(vehicleNames[key]) : vehicleNames[key]
    }
    const original = vehicles[(id - 1) % vehicles.length]
    if (!ego) return <Property label={t('Vehicle model')} value={name(original)} />
    return (
        <>
            <div className="flex items-center justify-between gap-2 my-1">
                <span className="text-muted-foreground">{t('Vehicle model')}</span>
                <Select
                    value={preferred && choices.includes(preferred) ? preferred : 'auto'}
                    onValueChange={(v) =>
                        useFleet.setState({ preferred: v === 'auto' ? undefined : v })
                    }
                >
                    <SelectTrigger
                        className="min-w-0 text-xs"
                        size="sm"
                        aria-label={t('Vehicle model')}
                    >
                        <SelectValue />
                    </SelectTrigger>
                    <SelectContent>
                        <SelectItem value="auto">
                            {t('Auto')} · {name(original)}
                        </SelectItem>
                        {choices.map((path) => (
                            <SelectItem key={path} value={path}>
                                {name(path)}
                            </SelectItem>
                        ))}
                    </SelectContent>
                </Select>
            </div>
            {vehicleModel(vehicles, id).startsWith('assets/cc0/') && (
                <PaintPicker />
            )}
        </>
    )
}

function Property({ label, value }: { label: string; value: ReactNode }) {
    return (
        <div className="property">
            <span>{label}</span>
            <span>{value}</span>
        </div>
    )
}
function Identifier({ label, value }: { label: string; value: string }) {
    const { t } = useTranslation()
    return (
        <Property
            label={label}
            value={
                <Hint label={t('Copy {{name}} ID', { name: label })}>
                    <Button
                        variant="ghost"
                        size="xs"
                        onClick={() =>
                            navigator.clipboard
                                ?.writeText(value)
                                .then(() => notify('success', t('ID copied')))
                                .catch(report)
                        }
                    >
                        {value.slice(0, 8)}
                        <Copy />
                    </Button>
                </Hint>
            }
        />
    )
}
const ScenarioPanel = lazy(() =>
    import('@/simulation/ScenarioPanel').then((m) => ({ default: m.ScenarioPanel })),
)

export function Inspector({ data }: { data: WorkspaceData }) {
    const { t } = useTranslation()
    const [tab, setTab] = useState('Inspector')
    useEffect(() => {
        const unsubCamera = useCamera.subscribe((current, previous) => {
            if (current.request !== previous.request && current.target === 'focus')
                setTab('Inspector')
        })
        const unsubUI = useUI.subscribe((current, previous) => {
            if (current.mode !== 'simulate') return
            const pickedEntity =
                current.selected === 'entity' &&
                (previous.selected !== 'entity' || current.entityId !== previous.entityId)
            const pickedJunction =
                current.selected === 'junction' &&
                (previous.selected !== 'junction' || current.junctionId !== previous.junctionId)
            const pickedSession =
                current.selected === 'session' && previous.selected !== 'session'
            if (pickedEntity || pickedJunction || pickedSession) setTab('Inspector')
        })
        return () => {
            unsubCamera()
            unsubUI()
        }
    }, [])
    const ui = useUI()
    const { mode, junctionId } = ui
    const editor = mode === 'road' || mode === 'traffic'
    const drive = mode === 'drive'
    const f = useFrameInfo(!editor)
    const e =
        drive && f
            ? observedActor(f, ui.entityId)
            : f?.snapshot.entities.find((e) => e.id === ui.entityId)
    const companion = e?.rider?.companion_id
    const hazard = f?.snapshot.hazards.find((h) => h.id === ui.entityId)
    const selected = drive && e ? 'entity' : ui.selected
    const candidate =
        drive && e?.id !== f?.ego_entity_id
            ? f?.snapshot.entities.find(
                  (a) => a.id === f.ego_entity_id && a.control_mode === 'ExternalControl',
              )
            : undefined
    const Icon = e ? symbol(e) : Car
    const p = data.active
    const n = data.network.data
    const j = junctionId !== undefined ? n?.junction_centers[junctionId] : undefined
    const signalCount =
        editor && n && junctionId !== undefined ? (signalIndex(n).counts.get(junctionId) ?? 0) : 0
    const signal = f?.snapshot.junction_signals.find((s) => s.junction_id === junctionId)
    return (
        <aside>
            {mode === 'simulate' && f ? (
                <div className="lab-header">
                    <Tabs className="lab-tabs flex-1 min-w-0" value={tab} onValueChange={setTab}>
                        <TabsList variant="line">
                            {(
                                [
                                    ['Inspector', 'Inspect', SlidersHorizontal],
                                    ['Weather', 'Weather', CloudSun],
                                    ['Pedestrians', 'Walk', Footprints],
                                    ['Events', 'Events', ListChecks],
                                ] as const
                            ).map(([key, shortLabel, TabIcon]) => (
                                <Hint key={key} label={t(key)}>
                                    <TabsTrigger value={key} aria-label={t(key)}>
                                        <TabIcon />
                                        <span>{t(shortLabel)}</span>
                                    </TabsTrigger>
                                </Hint>
                            ))}
                        </TabsList>
                    </Tabs>
                    <ClosePanel panel="inspector" />
                </div>
            ) : (
                <PanelTitle panel="inspector" title={drive ? t('Driving') : t('Inspector')} />
            )}
            <ScrollArea key={tab} className="min-h-0 flex-1">
                {mode === 'simulate' && f && tab !== 'Inspector' ? (
                    <Suspense fallback={null}>
                        <ScenarioPanel data={data} frame={f} panel={tab} />
                    </Suspense>
                ) : (
                    <>
                        {editor && p && (
                            <section>
                                <h3>
                                    <Waypoints />
                                    {t('Road network')}
                                </h3>
                                <Property
                                    label={t('Road markings')}
                                    value={n?.road_markings.length ?? '—'}
                                />
                                <Property
                                    label={t('Junctions')}
                                    value={Object.keys(n?.junction_centers ?? {}).length}
                                />
                                <Property
                                    label={t('Minimum elevation')}
                                    value={n ? n.bounds_min.z.toFixed(2) + ' m' : '—'}
                                />
                                <Property
                                    label={t('Maximum elevation')}
                                    value={n ? n.bounds_max.z.toFixed(2) + ' m' : '—'}
                                />
                            </section>
                        )}
                        {selected === 'entity' ? (
                            e ? (
                                <section>
                                    <h3>
                                        <Icon />
                                        {t(entityNames[e.kind])} #{e.id}
                                    </h3>
                                    <Property
                                        label={t('Control')}
                                        value={t(controlNames[e.control_mode])}
                                    />
                                    <Property
                                        label={t('State')}
                                        value={
                                            e.motion_status === 'Active'
                                                ? t('Active')
                                                : t('Stopped on contact')
                                        }
                                    />
                                    <Property
                                        label={t('Speed')}
                                        value={`${(3.6 * e.speed).toFixed(1)} km/h`}
                                    />
                                    {e.rider && (
                                        <>
                                            <Property
                                                label={t('Rider class')}
                                                value={t(e.rider.kind)}
                                            />
                                            {companion != null && (
                                                <Property
                                                    label={t('Companion')}
                                                    value={
                                                        <Button
                                                            size="xs"
                                                            variant="secondary"
                                                            onClick={() => {
                                                                selectEntity(companion)
                                                                navigate('focus')
                                                            }}
                                                        >
                                                            #{companion}
                                                        </Button>
                                                    }
                                                />
                                            )}
                                            {e.rider.borrowing && (
                                                <Property
                                                    label={t('Road position')}
                                                    value={t('Across the lane line')}
                                                />
                                            )}
                                            <Property
                                                label={t('Desired pace')}
                                                value={`${(e.rider.desired_speed_mps * 3.6).toFixed(1)} km/h`}
                                            />
                                            <Property
                                                label={t('Lateral position')}
                                                value={`${e.rider.offset_m.toFixed(2)} m`}
                                            />
                                        </>
                                    )}
                                    {e.kind === 'Pedestrian' || e.kind === 'Cyclist' ? (
                                        <Property
                                            label={t('Activity')}
                                            value={t(
                                                e.rider?.action ??
                                                    (e.pedestrian_behavior
                                                        ? Object.keys(e.pedestrian_behavior)[0]
                                                        : e.kind),
                                            )}
                                        />
                                    ) : (
                                        <>
                                            <Property
                                                label={t('Steering')}
                                                value={`${((180 * e.steering_angle) / Math.PI).toFixed(1)}°`}
                                            />
                                            {e.vehicle_model || e.vehicle_body ? (
                                                <Property
                                                    label={t('Vehicle model')}
                                                    value={t(e.vehicle_model ?? e.vehicle_body!)}
                                                />
                                            ) : (
                                                drive && (
                                                    <VehicleAppearance
                                                        id={e.id}
                                                        ego={e.id === f?.ego_entity_id}
                                                    />
                                                )
                                            )}
                                            {drive &&
                                                e.id === f?.ego_entity_id &&
                                                e.vehicle_model &&
                                                !workshopLivery[e.vehicle_model] && <PaintPicker />}
                                            {mode === 'simulate' &&
                                                f &&
                                                !ui.reviewing &&
                                                ui.status === 'connected' &&
                                                ui.runId === f.run_id && (
                                                    <WaitChain frame={f} vehicle={e.id} />
                                                )}
                                        </>
                                    )}{' '}
                                    {mode === 'simulate' && <Takeover data={data} vehicle={e} />}
                                    <h4>{t('World pose')}</h4>
                                    {(['x', 'y', 'z'] as const).map((axis) => (
                                        <Property
                                            key={axis}
                                            label={axis.toUpperCase()}
                                            value={`${e.pose.position[axis].toFixed(2)} m`}
                                        />
                                    ))}
                                    <Property
                                        label={t('Heading')}
                                        value={`${((e.pose.yaw * 180) / Math.PI).toFixed(1)}°`}
                                    />
                                </section>
                            ) : hazard ? (
                                <section>
                                    <h3>
                                        {t(hazard.kind)} #{hazard.id}
                                    </h3>
                                    <Property
                                        label={t('Position')}
                                        value={
                                            hazard.pose.position.x.toFixed(1) +
                                            ', ' +
                                            hazard.pose.position.y.toFixed(1) +
                                            ' m'
                                        }
                                    />
                                </section>
                            ) : (
                                <p className="px-3.5 py-2">{t('Participant left the session')}</p>
                            )
                        ) : selected === 'junction' && j ? (
                            <section>
                                <h3>
                                    <MapPin />
                                    {t('Junction')} {junctionId}
                                </h3>
                                <Property label="X" value={j.x.toFixed(2) + ' m'} />
                                <Property label="Y" value={j.y.toFixed(2) + ' m'} />
                                {editor ? (
                                    <Property label={t('Signals')} value={signalCount} />
                                ) : signal ? (
                                    <Signals signal={signal} data={data} />
                                ) : (
                                    <p className="text-muted-foreground">
                                        {f ? t('Unsignalized') : t('No active session')}
                                    </p>
                                )}
                            </section>
                        ) : !editor && selected === 'session' && f ? (
                            <section>
                                <h3>
                                    <Radio />
                                    {t(demo ? 'Session' : 'Shared session')}
                                </h3>
                                {data.launches.has(f.session_id) && (
                                    <Property label={t('Launch plan')} value={data.launches.get(f.session_id)} />
                                )}
                                <Property label={t('Revision')} value={'r' + f.revision} />
                                {p && p.revision !== f.revision && (
                                    <p className="px-0 py-1 text-destructive">
                                        {t('Revision mismatch', { revision: p.revision })}
                                    </p>
                                )}
                                <h4>{t('Clock')}</h4>
                                <Property label={t('Mode')} value={t(f.mode)} />
                                <Property label={t('Step duration')} value={`${f.dt * 1000} ms`} />
                                <Property label={t('Tick')} value={f.tick} />
                                <h4>{t('Session telemetry')}</h4>
                                <Property
                                    label={t('Participants')}
                                    value={f.snapshot.entities.length}
                                />
                                <Property
                                    label={t('Ego vehicle')}
                                    value={f.ego_entity_id == null ? '—' : (
                                        <Button
                                            size="xs"
                                            variant="link"
                                            onClick={() => selectEntity(f.ego_entity_id!, 2)}
                                        >
                                            #{f.ego_entity_id}
                                        </Button>
                                    )}
                                />
                                <Property
                                    label={t('Active contacts')}
                                    value={f.snapshot.active_contacts.length}
                                />
                                <details className="inspector-meta">
                                    <summary>{t('Diagnostics')}</summary>
                                    <Identifier label={t('Session')} value={f.session_id} />
                                    <Identifier label={t('Run')} value={f.run_id} />
                                </details>
                            </section>
                        ) : p ? (
                            <section>
                                <h3>
                                    <Waypoints />
                                    {p.name}
                                </h3>
                                <Property label={t('Revision')} value={'r' + p.revision} />
                                {!editor && (
                                    <>
                                        <h4>{t('Network')}</h4>
                                        <Property
                                            label={t('Driving lanes')}
                                            value={p.driving_lanes}
                                        />
                                        <Property label={t('Entries')} value={p.entry_lanes} />
                                        <Property label={t('Exits')} value={p.exit_lanes} />
                                        <Property
                                            label={t('Signalized junctions')}
                                            value={p.signalized_junctions}
                                        />
                                        <Property
                                            label={t('Crosswalks')}
                                            value={n?.crosswalks.length ?? '—'}
                                        />
                                        {mode === 'simulate' &&
                                            ui.status === 'idle' &&
                                            p.driving_lanes > 0 &&
                                            ui.role !== 'observer' && (
                                                <div className="mt-4 flex flex-col gap-1.5 border-t pt-3">
                                                    <Button
                                                        size="xs"
                                                        disabled={data.create.isPending}
                                                        onClick={() =>
                                                            data.create.mutate('realtime')
                                                        }
                                                    >
                                                        <Play />
                                                        {t('Start simulation')}
                                                    </Button>
                                                    <Button
                                                        size="xs"
                                                        variant="outline"
                                                        onClick={() => ui.switchMode('traffic')}
                                                    >
                                                        <TrafficCone />
                                                        {t('Edit traffic plan')}
                                                    </Button>
                                                </div>
                                            )}
                                        <details className="inspector-meta">
                                            <summary>{t('Diagnostics')}</summary>
                                            <Identifier label={t('Project')} value={p.project_id} />
                                        </details>
                                    </>
                                )}
                            </section>
                        ) : (
                            <div className="no-selection">
                                <Scan />
                                <p>{t('No selection')}</p>
                            </div>
                        )}
                        {candidate && (
                            <section>
                                <h3>
                                    <Car />
                                    {t('Vehicle')} #{candidate.id}
                                </h3>
                                <Takeover data={data} vehicle={candidate} />
                            </section>
                        )}
                    </>
                )}
            </ScrollArea>
        </aside>
    )
}

export function Status({ data }: { data: WorkspaceData }) {
    const { t } = useTranslation()
    const { status, paused, waitingForView, faulted, mode, reviewing } = useUI()
    const backend = useBackend((s) => s.name)
    const street = useCamera((s) => s.street)
    return (
        <footer>
            <span className={data.health.isSuccess ? 'online' : 'offline'}>
                {data.health.isSuccess
                    ? demo
                        ? t('Online demo')
                        : t('Server online')
                    : data.health.isLoading
                      ? t('Connecting')
                      : t('Server offline')}
            </span>
            <span className="workspace-status">
                <Activity />
                {mode === 'road' || mode === 'traffic'
                    ? t(mode)
                    : reviewing
                      ? t('Replay')
                      : status === 'connected'
                        ? faulted
                            ? t('Faulted')
                            : paused
                              ? t('Paused')
                              : waitingForView
                                ? t('Waiting for 3D view')
                                : t('Running')
                        : status === 'idle'
                          ? t('No active session')
                          : t(status)}
            </span>

            <StatusMessages
                hint={
                    mode === 'road' && data.road.tool === 'draw' && !data.road.state?.roads.length
                        ? t(data.road.options.curve ? 'First curve hint' : 'First road hint')
                        : undefined
                }
            />
            {backend && (
                <span className="viewport-status" title={t('Renderer')}>
                    <Gpu /> {backend}
                    {!data.empty && data.network.data && <code>{street ? '3D' : '2D'}</code>}
                </span>
            )}
            <button
                type="button"
                className="status-shortcuts"
                aria-label={t('Keyboard shortcuts')}
                title={`${t('Keyboard shortcuts')} (?)`}
                onClick={() => useUI.getState().toggle('shortcuts')}
            >
                ?
            </button>
        </footer>
    )
}
