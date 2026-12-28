import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Download, FlaskConical, Play, Square } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogTitle } from '@/components/ui/dialog'
import { safetyTrial, sameTrafficVersion } from '@/api/http'
import { diagnostic } from '@/i18n'
import { report } from '@/store/notices'
import type { TrafficPlansState, TrialResult, TrialFactor, TrialSetting } from '@/generated'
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

type Props = { id: string; state: TrafficPlansState; pending: boolean }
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

export function SafetyStudy({ id, state, pending }: Props) {
    const { t } = useTranslation()
    const [open, show] = useState(false)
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
                    <DialogTitle className="border-b px-4 py-3 text-sm">
                        {t('Safety study')}{' '}
                        <span className="ml-2 text-xs font-normal text-muted-foreground">
                            20 Hz · {t('Isolated trials')}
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
                                    {invalidRange ? (
                                        <p role="alert" className="col-span-full">
                                            {t('Different sweep values')}
                                        </p>
                                    ) : (
                                        <p className="field-note col-span-full">
                                            {t('Sweep hint')} · {current.name}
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
                        <div className="max-h-[44vh] overflow-auto">
                            {rows.length === 0 ? (
                                <div className="border-b px-4 py-7 text-center text-xs text-muted-foreground">
                                    {t('Safety study empty')}
                                </div>
                            ) : (
                            <table className="trial-table">
                                <thead>
                                    <tr>
                                        {[
                                            'Plan name',
                                            ...(variable ? [variable] : []),
                                            'Random seed',
                                            'Trial outcome',
                                            'Min TTC',
                                            'Min PET',
                                            'Max DRAC',
                                            'Critical time',
                                            'Exposed',
                                            'Peak braking',
                                            'First contact',
                                            'Impact speed',
                                            'Conflict pairs',
                                            'Total contacts',
                                        ].map((k) => (
                                            <th key={k}>{t(k)}</th>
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
                                        return (
                                            <tr
                                                key={[
                                                    row.request.plan_index,
                                                    row.request.seed,
                                                    row.request.setting?.value,
                                                ].join('-')}
                                            >
                                                <td>{row.plan_name}</td>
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
                                            </tr>
                                        )
                                    })}
                                </tbody>
                            </table>
                            )}
                        </div>
                        <div className="space-y-1 px-4 py-3 text-xs text-muted-foreground">
                            <div>{t('Study protocol')}</div>
                            <div>{t('Study metrics')}</div>
                            <div>{t('Pair counts')}</div>
                        </div>
                    </div>
                </DialogContent>
            </Dialog>
        </>
    )
}
