import { planTitle } from '@/i18n/planTitle'
import { OutlineFilter, PanelTitle, Section } from '@/shell/PanelTools'
import { InitialVehicles } from './InitialVehicles'
import { FlowService } from './FlowService'
import { SafetyStudy } from './SafetyStudy'
import { CurbStops } from './CurbStops'
import { useUI } from '@/store/uiStore'
import { SignalInspector } from './SignalStudio'
import { PlanEvents, PlanEventEditor } from '@/events/PlanEvents'
import { WalkFields } from './WalkFields'
import { PlanOptions } from './PlanOptions'
import { useRef, useState } from 'react'
import {
    ArrowLeft,
    Copy,
    Footprints,
    Layers,
    LocateFixed,
    MapPin,
    Plus,
    Route,
    TrafficCone,
    Trash2,
} from 'lucide-react'
import { useTranslation } from 'react-i18next'
import { flowKey } from './useTraffic'
import { laneLabel as lane } from './signalPreview'
import type { PlannedFlow } from '@/generated'
import { Hint } from '@/shell/Actions'
import type { WorkspaceData } from '@/shell/useWorkspace'
import { Button } from '@/components/ui/button'
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogTitle,
} from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { selectJunction, navigate } from '@/store/camera'
import { diagnostic } from '@/i18n'
import { PlanFields, Choice, Numeric } from './Fields'
import './traffic.css'

type Props = { data: WorkspaceData }
export type Editor = WorkspaceData['traffic']
function Action({
    label,
    disabled,
    onClick,
    icon: Icon,
}: {
    label: string
    disabled?: boolean
    onClick: () => void
    icon: typeof Plus
}) {
    return (
        <Hint label={label}>
            <Button
                aria-label={label}
                variant="ghost"
                size="icon-xs"
                disabled={disabled}
                onClick={onClick}
            >
                <Icon />
            </Button>
        </Hint>
    )
}
export function TrafficOutline({ data }: Props) {
    const { t } = useTranslation()
    const deletedAt = useRef(-Infinity)
    const [filter, setFilter] = useState('')
    const [confirmDelete, setConfirmDelete] = useState(false)
    const { state, plan, inspect, save, index, stage, junction, flow, pending } = data.traffic
    if (!state || !plan)
        return (
            <aside>
                <PanelTitle panel="outline" title={t('Outline')} />
            </aside>
        )
    const { plans, active } = state.plans
    const { walk } = data.traffic
    const walkers = plan.population.walkers
    const q = filter.toLowerCase().trim()
    const match = (s: string) => !q || s.toLowerCase().includes(q)
    const filteredPlans = plans
        .map((p, i) => ({ plan: p, i }))
        .filter(({ plan: p }) => match(planTitle(p.name)))
    const filteredFlows = plan.flows
        .map((f, i) => ({ flow: f, i }))
        .filter(({ flow: f }) => match(`${lane(f.entry)} ${lane(f.exit)} ${f.name}`))
    const filteredWalkers = walkers.filter((w) => match(w.name))
    const filteredTimings = Object.keys(state.timings).filter((id) =>
        match(`${t('Junction')} ${id}`),
    )
    const addWalk = () => {
        let n = 1
        const prefix = t('Pedestrian route') + ' '
        while (walkers.some((w) => w.name === prefix + n)) n++
        inspect()
        walk.begin(state.version, prefix + n)
    }
    const add = (copy: boolean) => {
        inspect()
        let n = 1
        const prefix = copy ? planTitle(plan.name) + ' · ' : t('Plan') + ' '
        while (plans.some((p) => p.name === prefix + n)) n++
        save((s) => ({
            plans: [...s.plans, { ...(copy ? s.plans[active] : state.template), name: prefix + n }],
            active: s.plans.length,
        }))
    }
    const createFlow = () => {
        inspect()
        stage({
            name: '',
            generated: false,
            keep: false,
            entry: state.entries[0].key,
            exit: state.exits[0].key,
            rate: 300,
            start_s: 0,
            policy: 'fixed',
        })
    }
    return (
        <aside>
            <PanelTitle panel="outline" title={t('Outline')} />
            <OutlineFilter label={t('Filter traffic outline')} value={filter} onChange={setFilter} />
            {data.traffic.dirty && (
                <div className="draft-banner" role="status">
                    <span className="truncate">{t('Draft active in inspector')}</span>
                    <Button
                        size="xs"
                        variant="ghost"
                        onClick={() => inspect()}
                    >
                        {t('Discard draft')}
                    </Button>
                </div>
            )}
            <div className="overflow-auto flex-1 plans inert:opacity-55" inert={data.traffic.dirty}>
                <Section
                    label={t('Plans')}
                    count={filteredPlans.length}
                    actions={
                        <>
                            <Action
                                label={t('New plan')}
                                icon={Plus}
                                disabled={pending}
                                onClick={() => add(false)}
                            />
                            <Action
                                label={t('Duplicate plan')}
                                icon={Copy}
                                disabled={pending}
                                onClick={() => add(true)}
                            />
                            <Action
                                label={t('Delete plan')}
                                icon={Trash2}
                                disabled={plans.length < 2 || pending}
                                onClick={() => setConfirmDelete(true)}
                            />
                        </>
                    }
                >
                    {filteredPlans.map(({ plan: p, i }) => (
                        <Button
                            variant="ghost"
                            key={i}
                            className="tree"
                            size="xs"
                            aria-pressed={
                                active === i &&
                                !flow &&
                                !walk.edit &&
                                !data.traffic.event &&
                                junction == null
                            }
                            onClick={() => {
                                inspect()
                                if (active !== i) save((s) => ({ ...s, active: i }))
                            }}
                        >
                            <Layers />
                            <span className="truncate">{planTitle(p.name)}</span>
                            {i === active && <span className="ml-auto text-primary">●</span>}
                        </Button>
                    ))}
                </Section>
                <Section
                    label={t('OD flows')}
                    count={filteredFlows.length}
                    actions={
                        <Action
                            label={t('Add flow')}
                            disabled={!state.entries.length || !state.exits.length}
                            icon={Plus}
                            onClick={createFlow}
                        />
                    }
                >
                    {filteredFlows.map(({ flow: f, i }) => (
                        <div key={flowKey(f)} className="flex items-center">
                            <Button
                                variant="ghost"
                                className="tree min-w-0 flex-1"
                                size="xs"
                                data-tour="flow"
                                aria-pressed={index === i}
                                onClick={() => inspect(i)}
                            >
                                <Route />
                                <span className="truncate">
                                    {lane(f.entry)} → {lane(f.exit)}
                                </span>
                                <span className="ml-auto font-mono">{f.rate}</span>
                            </Button>
                            <Action
                                label={t('Delete flow')}
                                icon={Trash2}
                                disabled={pending}
                                onClick={() => {
                                    // A fast response can slide another row under the second click.
                                    const now = performance.now()
                                    if (pending || now - deletedAt.current < 450) return
                                    deletedAt.current = now
                                    const target = flowKey(f)
                                    inspect()
                                    data.traffic.update((p) => ({
                                        ...p,
                                        flows: p.flows.filter((v) => flowKey(v) !== target),
                                    }))
                                }}
                            />
                        </div>
                    ))}
                    {!filteredFlows.length && (
                        <div className="empty">{t(q ? 'No matches' : 'No OD flows')}</div>
                    )}
                </Section>
                <Section
                    label={t('Pedestrian routes')}
                    count={filteredWalkers.length}
                    actions={
                        <Action
                            label={t('Add pedestrian route')}
                            icon={Plus}
                            disabled={pending || !data.network.data?.sidewalks.length}
                            onClick={addWalk}
                        />
                    }
                >
                    {filteredWalkers.map((w) => (
                        <Button
                            key={w.name}
                            variant="ghost"
                            size="xs"
                            className="tree"
                            aria-pressed={walk.edit?.original?.name === w.name}
                            onClick={() => {
                                inspect()
                                walk.begin(state.version, w.name, w)
                            }}
                        >
                            <Footprints />
                            <span className="truncate">{w.name}</span>
                            {w.schedule && (
                                <span className="ml-auto font-mono">{w.schedule.rate}/h</span>
                            )}
                        </Button>
                    ))}
                    {!filteredWalkers.length && (
                        <div className="empty">
                            {t(q ? 'No matches' : 'No pedestrian routes')}
                        </div>
                    )}
                </Section>
                <PlanEvents data={data} filter={q} />
                <Section label={t('Signalized junctions')} count={filteredTimings.length}>
                    {filteredTimings.map((id) => (
                        <Button
                            variant="ghost"
                            className="tree"
                            size="xs"
                            key={id}
                            aria-pressed={junction === Number(id)}
                            onClick={() => selectJunction(Number(id))}
                            onDoubleClick={() => navigate('focus')}
                        >
                            <TrafficCone />
                            {t('Junction')} {id}
                        </Button>
                    ))}
                    {!filteredTimings.length && (
                        <div className="empty">
                            {t(q ? 'No matches' : 'No signalized junctions')}
                        </div>
                    )}
                </Section>
            </div>
            <Dialog open={confirmDelete} onOpenChange={setConfirmDelete}>
                <DialogContent className="sm:max-w-sm gap-3 p-4">
                    <DialogTitle>{t('Delete plan?')}</DialogTitle>
                    <DialogDescription>
                        {t('Delete plan warning', { name: planTitle(plan.name) })}
                    </DialogDescription>
                    <DialogFooter>
                        <Button
                            size="sm"
                            variant="outline"
                            onClick={() => setConfirmDelete(false)}
                        >
                            {t('Cancel')}
                        </Button>
                        <Button
                            size="sm"
                            variant="destructive"
                            disabled={plans.length < 2 || pending}
                            onClick={() => {
                                setConfirmDelete(false)
                                inspect()
                                save((s) => ({
                                    plans: s.plans.filter((_, i) => i !== active),
                                    active: Math.max(0, active - 1),
                                }))
                            }}
                        >
                            {t('Delete plan')}
                        </Button>
                    </DialogFooter>
                </DialogContent>
            </Dialog>
        </aside>
    )
}
function FlowFields({ editor: e, flow: f }: { editor: Editor; flow: PlannedFlow }) {
    const { t } = useTranslation()
    const { state, plan, index, preview } = e
    if (!state || !plan) return null
    const edit = (patch: Partial<PlannedFlow>) => e.stage({ ...f, ...patch })
    const duplicate = plan.flows.some((v, i) => i !== index && flowKey(f) === flowKey(v))
    const apply = () => {
        const i = index ?? plan.flows.length
        e.update(
            (p) => {
                const flows = p.flows.slice()
                flows[i] = f
                return { ...p, flows }
            },
            () => e.inspect(i),
        )
    }
    return (
        <>
            <h4>
                <MapPin size={13} />
                {t('Route preview')}
            </h4>
            {(['entry', 'exit'] as const).map((k) => {
                const options = k === 'entry' ? state.entries : state.exits
                return (
                    <Choice
                        key={k}
                        label={t(k === 'entry' ? 'Entry lane' : 'Exit lane')}
                        value={lane(f[k])}
                        choices={options.map((o) => lane(o.key))}
                        set={(v) => {
                            const o = options.find((o) => lane(o.key) === v)
                            if (o) edit({ [k]: o.key })
                        }}
                    />
                )
            })}
            {preview.error ? (
                <p>{diagnostic(preview.error)}</p>
            ) : preview.data && !preview.data.reachable ? (
                <p>{t('No route to this exit')}</p>
            ) : duplicate ? (
                <p>{t('Duplicate entry, exit and routing policy')}</p>
            ) : null}
            <h4>{t('Departures')}</h4>
            <FlowService editor={e} flow={f} edit={edit} />
            <Numeric
                label={t('Flow rate')}
                unit={t('veh/h')}
                value={f.rate}
                min={1}
                max={180000}
                set={(rate) => edit({ rate })}
            />
            <Numeric
                label={t('Start time')}
                unit="s"
                value={f.start_s}
                max={4294967295}
                set={(start_s) => edit({ start_s })}
            />
            <Numeric
                label={t('Vehicle limit')}
                max={4294967295}
                value={f.count ?? 0}
                set={(count) => edit({ count: count || undefined })}
                hint={t('Continuous')}
            />
            <div className="flex gap-1 my-2">
                {(['fixed', 'adaptive', 'adaptive_road'] as const).map((policy) => (
                    <Button
                        key={policy}
                        size="xs"
                        className="flex-1"
                        disabled={
                            policy !== 'fixed' && (plan.model === 'CarlaTm' || !!f.stops?.length)
                        }
                        variant={f.policy === policy ? 'secondary' : 'outline'}
                        aria-pressed={f.policy === policy}
                        onClick={() => edit({ policy })}
                    >
                        {t(
                            policy === 'fixed'
                                ? 'Fixed route'
                                : policy === 'adaptive'
                                  ? 'Adaptive route'
                                  : 'Road exit',
                        )}
                    </Button>
                ))}
            </div>
            {f.policy === 'adaptive_road' && <p>{t('Road exit explanation')}</p>}
            {e.draft && (
                <div className="flex justify-end gap-1 mt-4">
                    <Button size="xs" variant="ghost" onClick={() => e.inspect(index)}>
                        {t('Cancel')}
                    </Button>
                    <Button
                        size="xs"
                        disabled={!preview.data?.reachable || duplicate || e.pending}
                        onClick={apply}
                    >
                        {t(index == null ? 'Add flow' : 'Save flow')}
                    </Button>
                </div>
            )}
        </>
    )
}
export function TrafficInspector({ data }: Props) {
    const { t } = useTranslation()
    const e = data.traffic
    const { plan, state, flow, junction } = e
    const timing = junction != null && state?.timings[junction]
    const subview = !!(e.event || e.walk.edit || flow || junction != null)
    return (
        <aside>
            <PanelTitle
                panel="inspector"
                title={
                    e.event
                        ? t('Experiment event')
                        : e.walk.edit
                          ? t('Pedestrian route')
                          : flow
                            ? t('OD flow')
                            : junction != null
                              ? t('Junction') + ' ' + junction
                              : t('Traffic plan')
                }
            />
            {subview && plan && (
                <div className="inspector-back">
                    <Button
                        size="xs"
                        variant="ghost"
                        className="min-w-0 justify-start px-1.5"
                        onClick={() => data.navigate(() => e.inspect())}
                    >
                        <ArrowLeft />
                        <span className="truncate">
                            {t('Back to plan')} · {planTitle(plan.name)}
                        </span>
                    </Button>
                    {junction != null && (
                        <Hint label={t('Focus selection')}>
                            <Button
                                size="icon-xs"
                                variant="ghost"
                                aria-label={t('Focus selection')}
                                onClick={() => navigate('focus')}
                            >
                                <LocateFixed />
                            </Button>
                        </Hint>
                    )}
                </div>
            )}
            <div className="traffic-fields flex-1 overflow-auto">
                {e.error && <p>{diagnostic(e.error)}</p>}
                {state &&
                    plan &&
                    (e.event ? (
                        <PlanEventEditor data={data} />
                    ) : e.walk.edit ? (
                        <WalkFields editor={e} view={data.network.data} />
                    ) : flow ? (
                        <FlowFields editor={e} flow={flow} />
                    ) : junction != null && !timing ? (
                        <div>
                            {t('Unsignalized')}
                            <Button
                                className="w-full mt-2"
                                size="xs"
                                onClick={() => {
                                    useUI.getState().switchMode('road')
                                    selectJunction(junction, 2)
                                }}
                            >
                                {t('Edit junction')}
                            </Button>
                        </div>
                    ) : timing ? (
                        <SignalInspector key={junction} data={data} id={junction} timing={timing} />
                    ) : (
                        <>
                            <Input
                                key={planTitle(plan.name)}
                                aria-label={t('Plan name')}
                                defaultValue={planTitle(plan.name)}
                                onKeyDown={(ev) => {
                                    if (ev.nativeEvent.isComposing) return
                                    if (ev.key === 'Enter') ev.currentTarget.blur()
                                    if (ev.key === 'Escape') {
                                        ev.currentTarget.value = planTitle(plan.name)
                                        ev.currentTarget.blur()
                                    }
                                }}
                                onBlur={(ev) => {
                                    const name = ev.target.value.trim()
                                    ev.target.value = planTitle(plan.name)
                                    if (name && name !== planTitle(plan.name))
                                        e.update((p) => ({ ...p, name }))
                                }}
                            />
                            <PlanOptions
                                key={`options-${data.active?.project_id}-${state.plans.active}`}
                                plan={plan}
                                state={state}
                                editor={e}
                            />
                            {data.active && (
                                <SafetyStudy
                                    key={`${data.active.project_id}:${state.plans.active}`}
                                    id={data.active.project_id}
                                    state={state}
                                    pending={e.pending}
                                    data={data}
                                />
                            )}
                            <InitialVehicles
                                key={`vehicles-${data.active?.project_id}-${state.plans.active}`}
                                data={data}
                            />
                            <CurbStops editor={e} />
                            <PlanFields
                                key={state.plans.active}
                                hasPlaza={!!data.network.data?.plaza_walks?.length}
                                plan={plan}
                                weather={state.weather}
                                update={e.update}
                            />
                        </>
                    ))}
            </div>
        </aside>
    )
}
