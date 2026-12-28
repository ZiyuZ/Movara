import { useState, useEffect } from 'react'
import { useTranslation } from 'react-i18next'
import { ChevronLeft, ChevronRight, Copy, Plus, Trash2, Check, TableProperties } from 'lucide-react'
import {
    Dialog,
    DialogContent,
    DialogHeader,
    DialogTitle,
    DialogDescription,
    DialogTrigger,
} from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import { NumberInput } from '@/components/ui/number-input'
import type {
    JunctionSignalSnapshot,
    JunctionTiming,
    SignalMarker3D,
    SignalStage,
    SignalLane,
} from '@/generated'
import { signalCycle, reviewSignals } from '@/api/http'
import { diagnostic } from '@/i18n'
import { directions, sameLane } from './signalPreview'

type Props = {
    project: string
    id: number
    timing: JunctionTiming
    markers: SignalMarker3D[]
    save: (v: Partial<JunctionTiming>) => void
    disabled: boolean
}
type Group = 'through' | 'left' | 'walk'
function blank(green_s: number): SignalStage {
    return {
        green_s,
        held_lanes: [],
        through: [false, false, false, false],
        left: [false, false, false, false],
        walk: [false, false],
    }
}
function initialStages(
    timing: JunctionTiming,
    markers: SignalMarker3D[],
    program: JunctionSignalSnapshot[],
) {
    if (timing.phasing_scheme === 'Custom') return timing.stages
    const dedicated = directions.map((d) =>
        markers.some((m) => m.approach === d && m.approach_lanes?.some((l) => l.left_turn_only)),
    )
    const stages: SignalStage[] = []
    for (const s of program) {
        if (!s.phase.endsWith('Green')) continue
        const group = blank(Math.max(s.remaining_s ?? 0, timing.min_green_s))
        const colors = [s.north_approach, s.south_approach, s.east_approach, s.west_approach]
        group.walk = [s.walk_north_south === 'Green', s.walk_east_west === 'Green']
        for (let i = 0; i < 4; i++) {
            group.through[i] = colors[i] === 'Green'
            group.left[i] = dedicated[i] && s.approach_left[i] === 'Green'
        }
        if (group.through.some(Boolean) || group.walk.some(Boolean)) stages.push(group)
        if (group.left.some(Boolean)) {
            const left = blank(
                s.phase.endsWith('LeftGreen')
                    ? group.green_s
                    : Math.max(
                          timing.min_green_s,
                          group.left[0] || group.left[1]
                              ? timing.ns_left_green_s
                              : timing.ew_left_green_s,
                      ),
            )
            left.left = group.left
            group.left = [false, false, false, false]
            stages.push(left)
        }
    }
    return stages
}
export function StageEditor(props: Props) {
    const { t } = useTranslation()
    const [open, show] = useState(false)
    return (
        <Dialog open={open} onOpenChange={show}>
            <DialogTrigger asChild>
                <Button
                    variant="outline"
                    size="xs"
                    className="w-full my-1"
                    disabled={props.disabled}
                >
                    <TableProperties />
                    {t('Stage matrix')}
                </Button>
            </DialogTrigger>
            {open && (
                <DialogContent className="sm:max-w-[790px] max-h-[90vh] gap-0 overflow-hidden rounded-md p-0">
                    <DialogHeader className="border-b px-4 py-3 pr-10">
                        <DialogTitle className="text-sm">
                            {t('Stage matrix')} · {t('Junction')} {props.id}
                        </DialogTitle>
                        <DialogDescription className="text-xs">
                            {t('Matrix help')}
                        </DialogDescription>
                    </DialogHeader>
                    <Matrix
                        key={JSON.stringify([props.project, props.id, props.timing])}
                        {...props}
                        close={() => show(false)}
                    />
                </DialogContent>
            )}
        </Dialog>
    )
}
function Matrix({
    project,
    id,
    timing,
    markers,
    save,
    disabled,
    close,
}: Props & { close: () => void }) {
    const { t } = useTranslation()
    const [stages, set] = useState<SignalStage[]>([])
    const [active, select] = useState(0)
    const [error, report] = useState('')
    const [validated, confirm] = useState<SignalStage[]>()
    const [initial] = useState(markers)
    useEffect(() => {
        let stale = false
        signalCycle(project, id, timing).then(
            (program) => {
                if (!stale) {
                    const next = initialStages(timing, initial, program)
                    set(next)
                    select((cur) => Math.min(cur, Math.max(0, next.length - 1)))
                }
            },
            (e) => {
                if (!stale) report(diagnostic(e))
            },
        )
        return () => {
            stale = true
        }
    }, [id, project, timing, initial])
    function custom(values: SignalStage[]): JunctionTiming {
        return {
            ...timing,
            phasing_scheme: 'Custom',
            phase_order: null,
            stages: values,
            right_turn_on_red: timing.right_turn_on_red,
        }
    }
    useEffect(() => {
        if (!stages.length) return
        let stale = false
        report('')
        const timer = setTimeout(() => {
            reviewSignals(project, id, custom(stages)).then(
                (issue) => {
                    if (!stale) {
                        if (issue) report(diagnostic(issue))
                        else confirm(stages)
                    }
                },
                (e) => {
                    if (!stale) report(diagnostic(e))
                },
            )
        }, 180)
        return () => {
            stale = true
            clearTimeout(timer)
        }
    }, [project, id, stages, timing])
    if (!stages.length) return <p>{error || t('Checking cycle')}</p>
    const stage = stages[Math.min(active, stages.length - 1)]
    function move(to: number) {
        const next = stages.slice()
        next.splice(active, 1)
        next.splice(to, 0, stage)
        select(to)
        set(next)
    }
    function insert(s: SignalStage) {
        set(stages.toSpliced(active + 1, 0, s))
        select(active + 1)
    }
    function members(group: Group, i: number) {
        if (group === 'walk') return []
        const lanes = new Map<number, SignalLane>()
        for (const m of markers)
            if (m.approach === directions[i])
                for (const l of m.approach_lanes ?? [])
                    if (l.left_turn_only === (group === 'left')) lanes.set(l.lane_index, l)
        return [...lanes.values()].sort((a, b) => Math.abs(a.key.lane_id) - Math.abs(b.key.lane_id))
    }
    function toggle(group: Group, i: number, n: number, lane?: SignalLane) {
        const next = structuredClone(stages)
        const s = next[n],
            lanes = members(group, i)
        const on = s[group][i]
        const released = lanes.filter((l) => on && !s.held_lanes.some((k) => sameLane(k, l.key)))
        s.held_lanes = s.held_lanes.filter((k) => !lanes.some((l) => sameLane(k, l.key)))
        if (!lane) s[group][i] = !on || released.length < lanes.length
        else {
            const now = lanes.filter((l) => released.includes(l) !== (l === lane))
            s[group][i] = now.length > 0
            if (now.length)
                s.held_lanes.push(...lanes.filter((l) => !now.includes(l)).map((l) => l.key))
        }
        set(next)
        select(n)
    }
    const rows = (group: Group, labels: string[]) =>
        labels.map((name, i) => {
            const lanes = members(group, i)
            const absent =
                group !== 'walk' &&
                markers.length > 0 &&
                !markers.some(
                    (m) =>
                        m.approach === directions[i] &&
                        m.approach_lanes?.some((l) => l.left_turn_only === (group === 'left')),
                )
            const label =
                group === 'walk'
                    ? t(name)
                    : t(name) + ' · ' + t(group === 'left' ? 'Dedicated left' : 'General lanes')
            return [
                <tr key={group + i} className={i === 0 ? 'matrix-divider' : ''}>
                    <th
                        scope="row"
                        className={absent ? 'text-muted-foreground' : ''}
                        title={absent ? t('No matching lane') : label}
                    >
                        {label}
                        {absent ? ' –' : ''}
                    </th>
                    {stages.map((s, n) => (
                        <td key={n} data-selected={n === active}>
                            <Button
                                size="xs"
                                variant="ghost"
                                className="matrix-cell"
                                disabled={absent && !s[group][i]}
                                aria-label={label + ' · ' + (n + 1)}
                                aria-pressed={s[group][i]}
                                onClick={() => toggle(group, i, n)}
                            >
                                {s[group][i] ? (
                                    lanes.some((l) =>
                                        s.held_lanes.some((k) => sameLane(k, l.key)),
                                    ) ? (
                                        '−'
                                    ) : (
                                        <Check />
                                    )
                                ) : (
                                    '·'
                                )}
                            </Button>
                        </td>
                    ))}
                </tr>,
                ...(lanes.length < 2
                    ? []
                    : lanes.map((l) => (
                          <tr key={l.lane_index}>
                              <th
                                  className="pl-4 font-mono text-muted-foreground"
                                  title={l.key.road_id}
                              >
                                  ↳ {t('Lane')} {l.key.lane_id}
                              </th>
                              {stages.map((s, n) => {
                                  const on =
                                      s[group][i] && !s.held_lanes.some((k) => sameLane(k, l.key))
                                  return (
                                      <td key={n} data-selected={n === active}>
                                          <Button
                                              className="matrix-cell"
                                              variant="ghost"
                                              size="xs"
                                              aria-label={
                                                  label + ' · ' + l.key.lane_id + ' · ' + (n + 1)
                                              }
                                              aria-pressed={on}
                                              onClick={() => toggle(group, i, n, l)}
                                          >
                                              {on ? <Check /> : '·'}
                                          </Button>
                                      </td>
                                  )
                              })}
                          </tr>
                      ))),
            ]
        })
    const cycle = stages.reduce((sum, s) => sum + s.green_s + timing.yellow_s + timing.all_red_s, 0)
    return (
        <div className="stage-matrix flex min-h-0 flex-col">
            <div className="max-h-[70vh] overflow-y-auto px-4 py-3">
                <div className="flex items-center gap-1">
                    <strong>
                        {t('Stage')} {active + 1}
                    </strong>
                    <Button
                        size="icon-xs"
                        variant="outline"
                        title={t('Move earlier')}
                        disabled={!active}
                        onClick={() => move(active - 1)}
                    >
                        <ChevronLeft />
                    </Button>
                    <Button
                        size="icon-xs"
                        variant="outline"
                        title={t('Move later')}
                        disabled={active === stages.length - 1}
                        onClick={() => move(active + 1)}
                    >
                        <ChevronRight />
                    </Button>
                    <Button
                        size="xs"
                        variant="outline"
                        disabled={stages.length >= 8}
                        onClick={() => insert(blank(Math.max(timing.min_green_s, 10)))}
                    >
                        <Plus />
                        {t('Add stage')}
                    </Button>
                    <Button
                        size="xs"
                        variant="ghost"
                        disabled={stages.length >= 8}
                        onClick={() => insert(structuredClone(stage))}
                    >
                        <Copy />
                        {t('Copy stage')}
                    </Button>
                    <Button
                        size="xs"
                        variant="ghost"
                        disabled={stages.length <= 2}
                        onClick={() => {
                            select(Math.max(0, active - 1))
                            set(stages.toSpliced(active, 1))
                        }}
                    >
                        <Trash2 />
                        {t('Delete stage')}
                    </Button>
                    <code className="ml-auto">{cycle.toFixed(1)} s</code>
                </div>
                <div className="overflow-x-auto mt-2">
                    <table>
                        <thead>
                            <tr>
                                <th>{t('Phase order')}</th>
                                {stages.map((_, i) => (
                                    <td key={i} data-selected={active === i}>
                                        <Button
                                            size="xs"
                                            variant="ghost"
                                            aria-pressed={active === i}
                                            onClick={() => select(i)}
                                        >
                                            {t('Stage')} {i + 1}
                                        </Button>
                                    </td>
                                ))}
                            </tr>
                        </thead>
                        <tbody>
                            <tr>
                                <th>{t('Green seconds')}</th>
                                {stages.map((s, i) => (
                                    <td key={i} data-selected={i === active}>
                                        <NumberInput
                                            label={t('Green seconds') + ' ' + (i + 1)}
                                            min={timing.min_green_s}
                                            max={90}
                                            step={0.1}
                                            value={s.green_s}
                                            set={(green_s) => {
                                                set(stages.with(i, { ...s, green_s }))
                                                select(i)
                                            }}
                                        />
                                    </td>
                                ))}
                            </tr>
                            {rows('through', directions)}
                            {rows('left', directions)}
                            {rows('walk', ['Walk NS', 'Walk EW'])}
                        </tbody>
                    </table>
                </div>
            </div>
            <div className="flex gap-2 items-center border-t px-4 py-2.5">
                <p
                    role="status"
                    className={'mr-auto ' + (error ? 'text-destructive' : 'text-muted-foreground')}
                >
                    {error || t(validated === stages ? 'Cycle checked' : 'Checking cycle')}
                </p>
                <Button size="xs" variant="outline" onClick={close}>
                    {t('Cancel')}
                </Button>
                <Button
                    size="xs"
                    disabled={disabled || validated !== stages || !!error}
                    onClick={() => {
                        save(custom(stages))
                        close()
                    }}
                >
                    {t('Apply cycle')}
                </Button>
            </div>
        </div>
    )
}
