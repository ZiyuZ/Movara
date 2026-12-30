import { planTitle } from '@/i18n/planTitle'
import { useEffect, useRef, useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { Download, FlaskConical, Play, Square } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogTitle } from '@/components/ui/dialog'
import { HelpTip } from '@/components/ui/help-tip'
import { putTrafficPlans, safetyTrial, sameTrafficVersion } from '@/api/http'
import { diagnostic } from '@/i18n'
import { markEdited } from '@/store/exports'
import { notify, report } from '@/store/notices'
import type { WorkspaceData } from '@/shell/useWorkspace'
import type {
    TrafficPlan,
    TrafficPlansState,
    TrialResult,
    TrialFactor,
    TrialSetting,
} from '@/generated'
import { Numeric, Choice } from './Fields'

const bounds = {
    ReactionDelay: { min: 0, max: 3, unit: 's', start: 0.4, end: 1.6 },
    CrossingDistance: { min: 3, max: 100, unit: 'm', start: 12, end: 32 },
    CrossingSpeed: { min: 0.1, max: 5.2, unit: 'm/s', start: 1.2, end: 5.2 },
} satisfies Record<TrialFactor, object>
type Scope = 'All plans' | 'Current plan' | TrialFactor
type Batch = {
    settings: string
    count: number
    status: 'running' | 'stopped' | 'failed' | 'finished'
    error?: string
}
type Case = { plan_index: number; setting?: TrialSetting }
function complete(row: Pick<TrialResult, 'observed_s' | 'skipped' | 'unattempted'>) {
    return row.observed_s > 0 && !row.skipped && !row.unattempted.length
}

type Props = { id: string; state: TrafficPlansState; pending: boolean; data: WorkspaceData }

function settingMatches(plan: TrafficPlan, setting?: TrialSetting | null) {
    if (!setting) return true
    if (setting.factor === 'ReactionDelay') {
        return (
            plan.drivers.classes.length === 1 &&
            Math.abs(plan.drivers.classes[0].reaction_delay_s - setting.value) < 1e-6
        )
    }
    const crossings = plan.events.filter((ev) => 'CrossFromSide' in ev.action)
    if (crossings.length !== 1) return false
    const action = crossings[0].action
    if (!('CrossFromSide' in action)) return false
    const current =
        setting.factor === 'CrossingDistance'
            ? action.CrossFromSide.ahead_distance_m
            : action.CrossFromSide.speed_mps
    return Math.abs(current - setting.value) < 1e-6
}

function applyTrialToPlan(base: TrafficPlan, seed: number, name: string, setting?: TrialSetting | null): TrafficPlan {
    const plan: TrafficPlan = {
        ...base,
        name,
        seed,
        drivers: {
            ...base.drivers,
            classes: base.drivers.classes.map((c) => ({ ...c })),
        },
        events: base.events.map((ev) =>
            'CrossFromSide' in ev.action
                ? { ...ev, action: { CrossFromSide: { ...ev.action.CrossFromSide } } }
                : ev,
        ),
    }
    if (setting) {
        if (setting.factor === 'ReactionDelay' && plan.drivers.classes.length === 1) {
            plan.drivers.classes[0].reaction_delay_s = setting.value
        } else if (
            setting.factor === 'CrossingDistance' ||
            setting.factor === 'CrossingSpeed'
        ) {
            const target = plan.events.find((ev) => 'CrossFromSide' in ev.action)
            if (target && 'CrossFromSide' in target.action) {
                if (setting.factor === 'CrossingDistance')
                    target.action.CrossFromSide.ahead_distance_m = setting.value
                else target.action.CrossFromSide.speed_mps = setting.value
            }
        }
    }
    return plan
}
function download(id: string, results: TrialResult[]) {
    const records = results.map(({ request, first_ego_impact: hit, ...row }) => ({
        project_id: id,
        ...request.version,
        plan_index: request.plan_index,
        factor: request.setting?.factor,
        value: request.setting?.value,
        complete: complete(row),
        seed: request.seed,
        dt: request.dt,
        steps: request.steps,
        threshold_s: request.threshold_s,
        ...row,
        unattempted: JSON.stringify(row.unattempted),
        skip_reasons: JSON.stringify(row.skip_reasons),
        impact_s: hit?.time_s,
        first: hit?.first,
        second: hit?.second,
        relative_speed_mps: hit?.relative_speed_mps,
    }))
    function cell(value: unknown) {
        const str = String(value ?? '')
        const safe = typeof value === 'string' && /^\s*[=+@-]/.test(str) ? "'" + str : str
        return '"' + safe.replaceAll('"', '""') + '"'
    }
    const rows = [Object.keys(records[0]), ...records.map((row) => Object.values(row))]
    const csv = rows.map((row) => row.map(cell).join(',')).join('\r\n')
    const a = document.createElement('a')
    a.href = URL.createObjectURL(new Blob(['\uFEFF', csv], { type: 'text/csv;charset=utf-8' }))
    a.download = 'movara-trials-' + id + '.csv'
    a.click()
    setTimeout(() => URL.revokeObjectURL(a.href), 30000)
}

export function SafetyStudy({ id, state, pending, data }: Props) {
    const { t } = useTranslation()
    const cache = useQueryClient()
    const [open, show] = useState(false)
    const [reproducing, setReproducing] = useState<string | null>(null)
    const [scope, setScope] = useState<Scope>('All plans')
    const [start, from] = useState(0)
    const [end, to] = useState(1)
    const [levels, resolution] = useState(5)
    const [seconds, duration] = useState(15)
    const [repeat, times] = useState(1)
    const [limit, threshold] = useState(1.5)
    const [seed, base] = useState(state.plans.plans[state.plans.active].seed)
    const [rows, results] = useState<TrialResult[]>([])
    const [batch, setBatch] = useState<Batch>()
    const running = batch?.status === 'running'
    const active = useRef<AbortController | null>(null)
    function stop() {
        if (!active.current) return
        active.current.abort()
        active.current = null
        setBatch((current) => current && { ...current, status: 'stopped' })
    }
    useEffect(() => () => active.current?.abort(), [])
    const stale = rows.length > 0 && !sameTrafficVersion(rows[0].request.version, state.version)
    const { plans, active: index } = state.plans
    const current = plans[index]
    const choices: Scope[] = ['All plans', 'Current plan']
    if (current.drivers.classes.length === 1) choices.push('ReactionDelay')
    if (current.events.filter((e) => 'CrossFromSide' in e.action).length === 1)
        choices.push('CrossingDistance', 'CrossingSpeed')
    const selected = choices.includes(scope) ? scope : 'Current plan'
    const factor = selected === 'All plans' || selected === 'Current plan' ? null : selected
    const cases: Case[] = factor
        ? Array.from({ length: levels }, (_, i) => ({
              plan_index: index,
              setting: {
                  factor,
                  value: Number((start + ((end - start) * i) / (levels - 1)).toFixed(6)),
              },
          }))
        : selected === 'Current plan'
          ? [{ plan_index: index }]
          : plans.map((_, plan_index) => ({ plan_index }))
    const count = cases.length * repeat
    const invalidRange = !!factor && start === end
    const settings = JSON.stringify([
        selected,
        factor && [start, end, levels],
        seed,
        repeat,
        seconds,
        limit,
    ])
    const changed = rows.length > 0 && batch?.settings !== settings
    const measured = rows.filter(complete)
    const variable = rows[0]?.request.setting?.factor
    async function reproduce(row: TrialResult, rowKey: string) {
        if (running || pending || reproducing || stale || !data.active?.driving_lanes) return
        const base = state.plans.plans[row.request.plan_index]
        if (!base) return
        setReproducing(rowKey)
        try {
            const setting = row.request.setting
            const exact = base.seed === row.request.seed && settingMatches(base, setting)
            const seedTag = t('Seed tag', { seed: row.request.seed })
            let planIndex = row.request.plan_index
            let label = `${planTitle(base.name)} · ${seedTag} (20 Hz)`
            if (!exact) {
                const detail = setting
                    ? `${setting.value} ${bounds[setting.factor].unit} · ${seedTag}`
                    : seedTag
                const cloneName = `${planTitle(base.name)} · ${detail}`
                const clone = applyTrialToPlan(base, row.request.seed, cloneName, setting)
                const existing = state.plans.plans.findIndex((p) => p.name === cloneName)
                const nextPlans = state.plans.plans.slice()
                if (existing >= 0) {
                    nextPlans[existing] = clone
                    planIndex = existing
                } else {
                    planIndex = nextPlans.length
                    nextPlans.push(clone)
                }
                const saved = await putTrafficPlans(id, {
                    plans: { plans: nextPlans, active: planIndex },
                    version: state.version,
                })
                markEdited(id)
                cache.setQueryData(['traffic', id, data.active?.revision], saved)
                label = `${cloneName} (20 Hz)`
            }
            show(false)
            notify('info', t('Reproducing trial notice', { seed: row.request.seed }))
            data.create.mutate({
                plan_index: planIndex,
                dt: row.request.dt,
                label,
                openDrawer: true,
            })
        } catch (error) {
            report(error)
        } finally {
            setReproducing(null)
        }
    }
    async function run() {
        if (active.current || invalidRange) return
        const controller = new AbortController()
        active.current = controller
        const request = { settings, count }
        setBatch({ ...request, status: 'running' })
        results([])
        try {
            for (let n = 0; n < repeat; n++) {
                for (const trial of cases) {
                    const row = await safetyTrial(
                        id,
                        {
                            version: state.version,
                            ...trial,
                            seed: seed + n,
                            steps: seconds * 20,
                            dt: 0.05,
                            threshold_s: limit,
                        },
                        controller.signal,
                    )
                    if (controller.signal.aborted) return
                    results((list) => [...list, row])
                }
            }
            setBatch({ ...request, status: 'finished' })
        } catch (error) {
            if (controller.signal.aborted) return
            setBatch({ ...request, status: 'failed', error: diagnostic(error) })
            report(error)
        } finally {
            if (active.current === controller) active.current = null
        }
    }
    return (
        <>
            <Button
                size="xs"
                variant="outline"
                className="w-full"
                data-tour="study"
                disabled={pending}
                onClick={() => show(true)}
            >
                <FlaskConical />
                {t('Safety study')}
            </Button>
            <Dialog
                open={open}
                onOpenChange={(v) => {
                    if (!v) stop()
                    show(v)
                }}
            >
                {/* Keep Stop in place as the results table grows. */}
                <DialogContent
                    aria-describedby={undefined}
                    className="top-[8vh] translate-y-0 gap-0 overflow-hidden rounded-md p-0 sm:max-w-[min(1170px,calc(100%-2rem))]"
                >
                    <DialogTitle className="flex items-center gap-2 border-b px-4 py-3 text-sm">
                        <span>{t('Safety study')}</span>
                        <span className="inline-flex items-center gap-1 text-xs font-normal text-muted-foreground">
                            20 Hz · {t('Isolated trials')}
                            <HelpTip label={t('Study protocol')} side="bottom" />
                        </span>
                    </DialogTitle>
                    <div className="max-h-[78vh] overflow-auto">
                        <fieldset
                            className="traffic-fields grid grid-cols-2 gap-x-5 sm:grid-cols-3"
                            disabled={running}
                            inert={running}
                        >
                            <Choice
                                label={t('Study scope')}
                                help={factor ? `${t('Sweep hint')} · ${planTitle(current.name)}` : undefined}
                                choices={choices}
                                value={selected}
                                display={(v) => t(v)}
                                set={(v) => {
                                    setScope(v)
                                    if (v !== 'All plans' && v !== 'Current plan') {
                                        from(bounds[v].start)
                                        to(bounds[v].end)
                                    }
                                }}
                            />
                            <Numeric
                                label={t('First seed')}
                                value={seed}
                                min={0}
                                max={Number.MAX_SAFE_INTEGER - 20}
                                set={base}
                            />
                            <Numeric
                                label={t('Repeats')}
                                value={repeat}
                                min={1}
                                max={20}
                                set={times}
                            />
                            <Numeric
                                label={t('Duration')}
                                value={seconds}
                                min={1}
                                max={120}
                                unit="s"
                                set={duration}
                            />
                            <Numeric
                                label={t('TTC threshold')}
                                value={limit}
                                min={0.1}
                                max={5}
                                step={0.1}
                                unit="s"
                                set={threshold}
                            />
                            {factor && (
                                <>
                                    <Numeric
                                        label={t('Sweep start')}
                                        value={start}
                                        min={bounds[factor].min}
                                        max={bounds[factor].max}
                                        unit={bounds[factor].unit}
                                        step={0.1}
                                        set={from}
                                    />
                                    <Numeric
                                        label={t('Sweep end')}
                                        value={end}
                                        min={bounds[factor].min}
                                        max={bounds[factor].max}
                                        unit={bounds[factor].unit}
                                        step={0.1}
                                        set={to}
                                    />
                                    <Numeric
                                        label={t('Sweep levels')}
                                        value={levels}
                                        min={2}
                                        max={21}
                                        set={resolution}
                                    />
                                    {invalidRange && (
                                        <p role="alert" className="col-span-full">
                                            {t('Different sweep values')}
                                        </p>
                                    )}
                                </>
                            )}
                        </fieldset>
                        <div className="flex items-center gap-3 border-y bg-muted/40 px-3 py-2 text-xs">
                            {running ? (
                                <Button size="xs" variant="outline" onClick={stop}>
                                    <Square />
                                    {t('Stop trials')} {rows.length}/{batch.count}
                                </Button>
                            ) : (
                                <Button
                                    size="xs"
                                    disabled={pending || invalidRange}
                                    onClick={run}
                                >
                                    <Play />
                                    {t('Run trials')} · {count}
                                </Button>
                            )}
                            {rows.length > 0 && (
                                <span className="tabular-nums">
                                    {t('Ego collisions')}{' '}
                                    {measured.filter((r) => r.first_ego_impact).length} /{' '}
                                    {measured.length} · {rows[0].request.steps / 20} s · TTC ≤{' '}
                                    {rows[0].request.threshold_s} s
                                </span>
                            )}
                            <Button
                                className="ml-auto"
                                size="xs"
                                variant="outline"
                                disabled={!rows.length}
                                onClick={() => download(id, rows)}
                            >
                                <Download />
                                CSV
                            </Button>
                        </div>
                        {batch?.status === 'failed' && (
                            <div role="alert" className="px-3 py-2 text-xs text-destructive">
                                {t('Trials failed')} ({rows.length}/{batch.count}) · {batch.error}
                            </div>
                        )}
                        <div role="status" className="text-xs text-amber-700 dark:text-amber-400">
                            {batch?.status === 'stopped' && (
                                <div className="px-3 py-1.5">
                                    {t('Trials stopped')} ({rows.length}/{batch.count})
                                </div>
                            )}
                            {(stale || changed) && (
                                <div className="px-3 py-1.5">
                                    {t(stale ? 'Previous revision' : 'Previous trial settings')}
                                </div>
                            )}
                        </div>
                        <div className="max-h-[56vh] overflow-auto">
                            {rows.length === 0 ? (
                                <div className="px-4 py-7 text-center text-xs text-muted-foreground">
                                    {t('Safety study empty')}
                                </div>
                            ) : (
                            <table className="trial-table">
                                <thead>
                                    <tr>
                                        {(
                                            [
                                                ['Plan name', undefined],
                                                ...(variable ? [[variable, undefined] as const] : []),
                                                ['Random seed', undefined],
                                                ['Trial outcome', undefined],
                                                ['Min TTC', 'TTC help'],
                                                ['Min PET', 'PET help'],
                                                ['Max DRAC', 'DRAC help'],
                                                ['Critical time', undefined],
                                                ['Exposed', undefined],
                                                ['Peak braking', undefined],
                                                ['First contact', undefined],
                                                ['Impact speed', undefined],
                                                ['Conflict pairs', 'Pair counts'],
                                                ['Total contacts', undefined],
                                                ['Reproduce', undefined],
                                            ] as const
                                        ).map(([k, help]) => (
                                            <th key={k}>
                                                <span className="inline-flex items-center gap-1">
                                                    {t(k)}
                                                    {help && <HelpTip label={t(help)} side="bottom" />}
                                                </span>
                                            </th>
                                        ))}
                                    </tr>
                                </thead>
                                <tbody>
                                    {rows.map((row) => {
                                        const hit = row.first_ego_impact
                                        const missing = row.skipped + row.unattempted.length
                                        const outcome = hit
                                            ? 'Ego impact'
                                            : !row.ego_id
                                              ? 'No ego'
                                              : row.exposed_s > 0
                                                ? 'TTC alert'
                                                : 'No TTC alert'
                                        const issue = [
                                            ...row.skip_reasons,
                                            ...row.unattempted,
                                        ].join(' · ')
                                        const rowKey = [
                                            row.request.plan_index,
                                            row.request.seed,
                                            row.request.setting?.value,
                                        ].join('-')
                                        return (
                                            <tr key={rowKey}>
                                                <td>{planTitle(row.plan_name)}</td>
                                                {variable && (
                                                    <td>
                                                        {row.request.setting?.value}{' '}
                                                        {bounds[variable].unit}
                                                    </td>
                                                )}
                                                <td>{row.request.seed}</td>
                                                <td
                                                    className={
                                                        hit
                                                            ? 'text-destructive'
                                                            : row.exposed_s
                                                              ? 'text-amber-700 dark:text-amber-400'
                                                              : ''
                                                    }
                                                >
                                                    {t(outcome)}
                                                    {missing > 0 && (
                                                        <div
                                                            className="text-destructive"
                                                            title={issue}
                                                        >
                                                            {t('Missed events')} · {missing}
                                                        </div>
                                                    )}
                                                </td>
                                                <td>
                                                    {row.min_ttc_s == null
                                                        ? '—'
                                                        : row.min_ttc_s < 0.001
                                                          ? '<0.001'
                                                          : row.min_ttc_s.toFixed(3)}
                                                </td>
                                                <td>
                                                    {row.min_pet_s == null
                                                        ? '—'
                                                        : row.min_pet_s.toFixed(2) +
                                                          (row.pet_other_id != null
                                                              ? ' · #' + row.pet_other_id
                                                              : '')}
                                                </td>
                                                <td>
                                                    {row.max_drac_mps2 == null
                                                        ? '—'
                                                        : row.max_drac_mps2.toFixed(2)}
                                                </td>
                                                <td>
                                                    {row.critical_tick == null
                                                        ? '—'
                                                        : (
                                                              row.critical_tick * row.request.dt
                                                          ).toFixed(2) +
                                                          ' · #' +
                                                          row.other_id}
                                                </td>
                                                <td>
                                                    {row.observed_s
                                                        ? row.exposed_s.toFixed(2)
                                                        : '—'}
                                                </td>
                                                <td>
                                                    {row.observed_s
                                                        ? row.peak_braking_mps2.toFixed(2)
                                                        : '—'}
                                                </td>
                                                <td>{hit?.time_s.toFixed(3) ?? '—'}</td>
                                                <td>{hit?.relative_speed_mps.toFixed(2) ?? '—'}</td>
                                                <td>
                                                    {row.vehicle_pairs} / {row.cyclist_pairs} /{' '}
                                                    {row.pedestrian_pairs}
                                                </td>
                                                <td>{row.total_impacts}</td>
                                                <td>
                                                    <Button
                                                        size="xs"
                                                        variant="ghost"
                                                        className="h-6 px-1.5"
                                                        title={t(
                                                            stale
                                                                ? 'Previous revision'
                                                                : 'Reproduce in 20 Hz simulation',
                                                        )}
                                                        aria-label={t(
                                                            'Reproduce in 20 Hz simulation',
                                                        )}
                                                        disabled={
                                                            stale ||
                                                            running ||
                                                            pending ||
                                                            !!reproducing ||
                                                            !data.active?.driving_lanes
                                                        }
                                                        onClick={() => void reproduce(row, rowKey)}
                                                    >
                                                        <Play className="size-3" />
                                                        {t('Reproduce')}
                                                    </Button>
                                                </td>
                                            </tr>
                                        )
                                    })}
                                </tbody>
                            </table>
                            )}
                        </div>
                    </div>
                </DialogContent>
            </Dialog>
        </>
    )
}
