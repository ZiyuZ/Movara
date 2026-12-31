import { Coordination } from './Coordination'
import { useUI } from '@/store/uiStore'
import { NumberInput } from '@/components/ui/number-input'
import { useState, useLayoutEffect, useEffect, useMemo } from 'react'
import { useQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import {
    ChevronLeft,
    ChevronRight,
    Pause,
    Play,
    SkipForward,
    SkipBack,
    Copy,
    RotateCcw,
    X,
} from 'lucide-react'
import { Switch } from '@/components/ui/switch'
import { Button } from '@/components/ui/button'
import { HelpTip } from '@/components/ui/help-tip'
import type { JunctionTiming, JunctionSignalSnapshot, SignalColor } from '@/generated'
import { signalCycle, roadState } from '@/api/http'
import type { WorkspaceData } from '@/shell/useWorkspace'
import { selectJunction } from '@/store/camera'
import { diagnostic } from '@/i18n'
import { Choice, TimingFields } from './Fields'
import { approachLamp, movementColor, sameLane, useSignalPreview } from './signalPreview'
import { StageEditor } from './StageEditor'
import './signal.css'

type Props = { data: WorkspaceData; id: number; timing: JunctionTiming }
function timingPatch({ data, id, timing }: Props) {
    return (value: Partial<JunctionTiming>) =>
        data.traffic.update((p) => {
            const current = p.timings[id] ?? timing
            const next = { ...current, ...value }
            if (next.phasing_scheme === 'SplitApproach') {
                // Materialize inherited times before editing one of the paired approaches.
                const base = value.phasing_scheme ? next : current
                next.south_green_s ??= base.ns_green_s
                next.west_green_s ??= base.ew_green_s
            }
            return { ...p, timings: { ...p.timings, [id]: next } }
        })
}
function intervalField({ phase, timing }: JunctionSignalSnapshot) {
    if (phase.startsWith('AllRed')) return { key: 'all_red_s', min: 0, max: 5 }
    if (phase.endsWith('Yellow')) return { key: 'yellow_s', min: 1, max: 8 }
    if (phase === 'SouthApproachGreen' || phase === 'WestApproachGreen')
        return {
            key: phase === 'SouthApproachGreen' ? 'south_green_s' : 'west_green_s',
            min: timing.min_green_s,
            max: 90,
        }
    const ns = phase.startsWith('North') || phase.startsWith('South')
    if (phase.endsWith('LeftGreen'))
        return { key: ns ? 'ns_left_green_s' : 'ew_left_green_s', min: 3, max: 60 }
    return { key: ns ? 'ns_green_s' : 'ew_green_s', min: timing.min_green_s, max: 90 }
}
export function SignalInspector({ data, id, timing }: Props) {
    const { t } = useTranslation()
    const { state, plan, update, pending } = data.traffic
    const [source, choose] = useState('')
    if (!state || !plan) return null
    const others = Object.keys(state.timings).filter((k) => Number(k) !== id)
    const patch = timingPatch({ data, id, timing })
    const from = others.includes(source) ? source : others[0]
    const markers = data.network.data?.signals.filter((m) => m.dynamic) ?? []
    // A lane index is local to its source junction. Copy by approach and lane rank only.
    function copiedTiming() {
        if (!from) return
        const copy = structuredClone(state!.timings[from])
        copy.offset_s = timing.offset_s
        for (const stage of copy.stages)
            for (const [i, key] of stage.held_lanes.entries()) {
                const marker = markers.find(
                    (m) =>
                        m.junction_id === Number(from) &&
                        m.approach_lanes?.some((l) => sameLane(l.key, key)),
                )
                if (!marker?.approach) return
                const candidates = markers
                    .filter((m) => m.junction_id === id && m.approach === marker.approach)
                    .flatMap((m) => m.approach_lanes ?? [])
                    .filter((l) => Math.abs(l.key.lane_id) === Math.abs(key.lane_id))
                if (candidates.length !== 1) return
                stage.held_lanes[i] = candidates[0].key
            }
        return copy
    }
    const copy = copiedTiming()
    return (
        <>
            <Button
                size="xs"
                className="w-full"
                variant="outline"
                onClick={() => {
                    useUI.getState().switchMode('road')
                    selectJunction(id, 2)
                }}
            >
                {t('Edit lane movements')}
            </Button>
            <TimingFields timing={timing} change={patch} />
            <StageEditor
                project={data.active!.project_id}
                id={id}
                timing={timing}
                markers={
                    data.network.data?.signals.filter((s) => s.dynamic && s.junction_id === id) ??
                    []
                }
                save={patch}
                disabled={pending}
            />
            <Coordination data={data} id={id} />
            {(timing.phasing_scheme === 'TwoPhase' || timing.phasing_scheme === 'ProtectedLeft' || timing.phasing_scheme === 'Custom') && (
                <label>
                    <span className="inline-flex items-center gap-1">
                        {t('Signal countdown')}
                        <HelpTip label={t('Signal countdown help')} />
                    </span>
                    <Switch
                        size="sm"
                        disabled={pending}
                        checked={timing.countdown ?? false}
                        onCheckedChange={(countdown) => patch({ countdown })}
                    />
                </label>
            )}
            <label>
                <span className="inline-flex items-center gap-1">
                    {t('Right on red')}
                    <HelpTip
                        label={
                            timing.phasing_scheme === 'Custom'
                                ? `${t('Fixed custom')} ${t('Signal preview help')}`
                                : t('Signal preview help')
                        }
                    />
                </span>
                <Switch
                    size="sm"
                    checked={timing.right_turn_on_red}
                    onCheckedChange={(right_turn_on_red) => patch({ right_turn_on_red })}
                />
            </label>
            {others.length > 0 && (
                <>
                    <h4>{t('Copy timing')}</h4>
                    <Choice
                        label={t('Source junction')}
                        choices={others}
                        value={from}
                        display={(v) => t('Junction') + ' ' + v}
                        set={choose}
                    />
                    <Button
                        className="w-full"
                        size="xs"
                        variant="outline"
                        disabled={pending || !copy}
                        title={!copy ? t('Different approaches') : undefined}
                        onClick={() => copy && patch(copy)}
                    >
                        <Copy />
                        {t('Copy keeping offset')}
                    </Button>
                </>
            )}
            <Button
                className="w-full mt-2"
                size="xs"
                variant="ghost"
                disabled={pending || !plan.timings[id]}
                onClick={() =>
                    update((p) => {
                        const timings = { ...p.timings }
                        delete timings[id]
                        return { ...p, timings }
                    })
                }
            >
                <RotateCcw />
                {t('Reset timing')}
            </Button>
        </>
    )
}

type Channel =
    | 'leftN'
    | 'leftS'
    | 'leftE'
    | 'leftW'
    | keyof Pick<
          JunctionSignalSnapshot,
          | 'north_south'
          | 'east_west'
          | 'north_south_left'
          | 'east_west_left'
          | 'north_approach'
          | 'south_approach'
          | 'east_approach'
          | 'west_approach'
          | 'walk_north_south'
          | 'walk_east_west'
      >
const labels: Record<Channel, string> = {
    leftN: 'North left',
    leftS: 'South left',
    leftE: 'East left',
    leftW: 'West left',
    north_south: 'NorthSouth',
    east_west: 'EastWest',
    north_south_left: 'N–S left',
    east_west_left: 'E–W left',
    north_approach: 'North',
    south_approach: 'South',
    east_approach: 'East',
    west_approach: 'West',
    walk_north_south: 'Walk NS',
    walk_east_west: 'Walk EW',
}
function channelColor(s: JunctionSignalSnapshot, k: Channel) {
    switch (k) {
        case 'leftN':
            return s.approach_left[0]
        case 'leftS':
            return s.approach_left[1]
        case 'leftE':
            return s.approach_left[2]
        case 'leftW':
            return s.approach_left[3]
        default:
            return s[k]
    }
}
function channels(v: JunctionTiming): Channel[] {
    if (v.phasing_scheme === 'Custom') {
        const left: Channel[] = ['leftN', 'leftS', 'leftE', 'leftW']
        return [
            'north_approach',
            'south_approach',
            'east_approach',
            'west_approach',
            ...left.filter((_, i) => v.stages.some((s) => s.left[i])),
            'walk_north_south',
            'walk_east_west',
        ]
    }
    const motor: Channel[] =
        v.phasing_scheme === 'SplitApproach'
            ? ['north_approach', 'south_approach', 'east_approach', 'west_approach']
            : v.phasing_scheme === 'ProtectedLeft'
              ? ['north_south', 'north_south_left', 'east_west', 'east_west_left']
              : ['north_south', 'east_west']
    return [...motor, 'walk_north_south', 'walk_east_west']
}
function lamp(c: SignalColor) {
    return 'var(--lamp-' + c + ')'
}
const seconds = (s: number) => Math.round(s * 10) / 10
const wrap = (t: number, d: number) => ((t % d) + d) % d
export default function SignalStudio({ data, id, timing }: Props) {
    const { t } = useTranslation()
    const project = data.active!
    const pid = project.project_id
    const program = useQuery({
        queryKey: ['signal-program', pid, project.revision, id, timing],
        queryFn: () => signalCycle(pid, id, timing),
        staleTime: Infinity,
        gcTime: 30000,
    })
    const roads = useQuery({
        queryKey: ['road', pid, project.revision],
        queryFn: () => roadState(pid),
        staleTime: Infinity,
    })
    const turns = roads.data?.junctions.find((j) => j.index === id)?.movements
    const missing =
        timing.phasing_scheme === 'ProtectedLeft' && turns?.length
            ? ['NorthSouth', 'EastWest'].filter(
                  (group) => !turns.some((m) => m.group === group && m.left_only && m.allowed),
              )
            : []
    const [review, setReview] = useState(0)
    const [clock, seek] = useState(0)
    const [playing, play] = useState(false)
    const [rate, speed] = useState(1)
    let cycle = 0
    const intervals = (program.data ?? []).flatMap((s) => {
        const duration = s.remaining_s ?? 0
        const start = cycle
        cycle += duration
        return duration > 0 ? [{ s, duration, start }] : []
    })
    const elapsed = cycle ? wrap(clock - timing.offset_s, cycle) : 0
    const index = intervals.findLastIndex((v) => v.start <= elapsed + 1e-8)
    const current = intervals[index]
    const snapshot = current?.s
    const pairs = useMemo(
        () =>
            (turns ?? []).flatMap((a, i) => {
                if (!snapshot || !turns || movementColor(a, snapshot) !== 'Green') return []
                return a.conflicts.flatMap((k) => {
                    const b = turns[k]
                    if (
                        k <= i ||
                        (a.from === b.from && a.visit === b.visit && a.lane === b.lane) ||
                        movementColor(b, snapshot) !== 'Green'
                    )
                        return []
                    return [[a, b]]
                })
            }),
        [snapshot, turns],
    )
    const pair = pairs[review - 1]
    useLayoutEffect(() => setReview(0), [snapshot, turns])
    useLayoutEffect(() => {
        useSignalPreview.setState({
            playCycle: (seconds, rate) => {
                seek(timing.offset_s + seconds)
                speed(rate)
                play(true)
            },
            lights: snapshot ? { junction_signals: [snapshot] } : undefined,
            turns,
            pair,
        })
        return () =>
            useSignalPreview.setState({
                playCycle: undefined,
                lights: undefined,
                turns: undefined,
                pair: undefined,
            })
    }, [snapshot, turns, pair, timing.offset_s])
    useEffect(() => {
        if (!playing || !cycle) return
        let last = performance.now()
        const handle = setInterval(() => {
            const now = performance.now(),
                dt = (now - last) / 1000
            last = now
            seek((time) => wrap(time + rate * dt, cycle))
        }, 50)
        return () => clearInterval(handle)
    }, [playing, rate, cycle])
    function goto(pos: number) {
        play(false)
        seek(wrap(pos + timing.offset_s, cycle))
    }
    if (!snapshot)
        return program.error ? (
            <div className="signal-studio">{diagnostic(program.error)}</div>
        ) : null
    const custom = timing.phasing_scheme === 'Custom'
    const tracks = channels(timing).flatMap((k) => {
        const index = [
            'north_approach',
            'south_approach',
            'east_approach',
            'west_approach',
            'leftN',
            'leftS',
            'leftE',
            'leftW',
        ].indexOf(k)
        const direction = (['North', 'South', 'East', 'West'] as const)[index % 4]
        const heads =
            index < 0
                ? []
                : (data.network.data?.signals ?? [])
                      .filter((m) => m.junction_id === id && m.approach === direction)
                      .flatMap((m) => m.approach_lanes ?? [])
                      .filter((l) => l.left_turn_only === (index >= 4))
        if (
            custom &&
            heads.some((l) =>
                timing.stages.some((s) => s.held_lanes.some((v) => sameLane(v, l.key))),
            )
        )
            return heads.map((l) => ({
                key: k + l.lane_index,
                name: t(labels[k]) + ' · ' + l.key.lane_id,
                color: (s: JunctionSignalSnapshot) =>
                    approachLamp(s, direction, l.left_turn_only, l.key),
            }))
        return [
            {
                key: k,
                name: t(labels[k]),
                color: (s: JunctionSignalSnapshot) => channelColor(s, k),
            },
        ]
    })
    const greens = intervals.filter((v) => v.s.phase.endsWith('Green'))
    const active = greens.findLastIndex((v) => v.start <= elapsed + 1e-8)
    function move(delta: number) {
        const order = greens.map((v) => v.s.phase)
        const next = active + delta
        if (next < 0 || next >= order.length) return
        ;[order[next], order[active]] = [order[active], order[next]]
        const [a, b, c, d] = order
        const before = greens[active],
            adjacent = greens[next]
        goto(
            delta === 1
                ? before.start + adjacent.duration + timing.yellow_s + timing.all_red_s
                : adjacent.start,
        )
        if (custom) {
            const stages = timing.stages.slice()
            ;[stages[active], stages[next]] = [stages[next], stages[active]]
            return patch({ stages })
        }
        patch({ phase_order: order.length === 2 ? [a, b] : [a, b, c, d] })
    }
    const field = intervalField(snapshot)
    const patch = timingPatch({ data, id, timing })
    return (
        <div className="signal-studio">
            <header>
                <strong>
                    {t('Cycle preview')} · {id}
                </strong>
                <span className="font-mono">{seconds(cycle)} s</span>
                <Button
                    size="icon-xs"
                    variant="ghost"
                    aria-label={t('Previous interval')}
                    onClick={() => goto(intervals.at(index - 1)!.start)}
                >
                    <SkipBack />
                </Button>
                <Button
                    size="icon-xs"
                    variant="outline"
                    data-tour="cycle"
                    aria-label={t(playing ? 'Pause preview' : 'Play preview')}
                    onClick={() => play(!playing)}
                >
                    {playing ? <Pause /> : <Play />}
                </Button>
                <Button
                    size="icon-xs"
                    variant="ghost"
                    aria-label={t('Next interval')}
                    onClick={() => goto(intervals[(index + 1) % intervals.length].start)}
                >
                    <SkipForward />
                </Button>
                <Button size="xs" variant="ghost" onClick={() => speed(rate === 1 ? 4 : 1)}>
                    {rate}×
                </Button>
                <Button
                    size="xs"
                    variant="ghost"
                    title={t('At simulation start')}
                    onClick={() => {
                        play(false)
                        seek(0)
                    }}
                >
                    t = 0
                </Button>
                <span className="ml-auto truncate">
                    {custom ? active + 1 + ' · ' : null}
                    {t(snapshot.phase)}
                </span>
                {playing ? (
                    <output>{(current.duration - (elapsed - current.start)).toFixed(1)} s</output>
                ) : (
                    <label className="phase-length">
                        {t('Interval duration')}
                        <NumberInput
                            key={current.start}
                            label={t('Interval duration')}
                            value={current.duration}
                            min={field.min}
                            max={field.max}
                            step={0.1}
                            disabled={data.traffic.pending}
                            set={(value) =>
                                snapshot.phase === 'CustomGreen'
                                    ? patch({
                                          stages: timing.stages.with(active, {
                                              ...timing.stages[active],
                                              green_s: value,
                                          }),
                                      })
                                    : patch({ [field.key]: value })
                            }
                        />{' '}
                        s
                    </label>
                )}
                <Button
                    size="icon-xs"
                    variant="ghost"
                    aria-label={t('Close')}
                    title={t('Close') + ' · Esc'}
                    onClick={() => data.traffic.inspect()}
                >
                    <X />
                </Button>
            </header>
            <div className="flex flex-wrap gap-1 items-center mb-1">
                <span className="mr-1 text-muted-foreground">{t('Phase order')}</span>
                {greens.map(({ s, start }, i) => (
                    <Button
                        key={start}
                        variant={active === i ? 'secondary' : 'ghost'}
                        size="xs"
                        aria-pressed={active === i}
                        onClick={() => goto(start)}
                    >
                        {custom ? t('Stage') + ' ' + (i + 1) : i + 1 + ' · ' + t(s.phase)}
                    </Button>
                ))}
                <Button
                    size="icon-xs"
                    variant="outline"
                    title={t('Move earlier')}
                    disabled={data.traffic.pending || active === 0 || playing}
                    onClick={() => move(-1)}
                >
                    <ChevronLeft />
                </Button>
                <Button
                    size="icon-xs"
                    variant="outline"
                    title={t('Move later')}
                    disabled={data.traffic.pending || active === greens.length - 1 || playing}
                    onClick={() => move(1)}
                >
                    <ChevronRight />
                </Button>
                <Button
                    size="icon-xs"
                    variant="ghost"
                    title={t('Default order')}
                    hidden={custom}
                    disabled={data.traffic.pending || !timing.phase_order}
                    onClick={() => patch({ phase_order: null })}
                >
                    <RotateCcw />
                </Button>
                {!!pairs.length && (
                    <Button
                        size="xs"
                        className="ml-auto text-amber-700 dark:text-amber-400"
                        variant="outline"
                        title={t('Conflict note')}
                        onClick={() => {
                            play(false)
                            setReview((review + 1) % (pairs.length + 1))
                        }}
                    >
                        {t('Concurrent paths')} · {pair ? review + '/' : ''}
                        {pairs.length}
                    </Button>
                )}
            </div>
            {pair && (
                <div className="flex flex-wrap gap-2 mb-1 items-center">
                    {pair.map((m, i) => (
                        <span
                            key={i}
                            className="font-mono border-l-4 pl-1"
                            style={{ borderColor: i ? '#ff9455' : '#23b9eb' }}
                        >
                            {m.from}/{m.lane} → {m.to}/{m.target}
                        </span>
                    ))}
                    <span>{t('Conflict note')}</span>
                    <Button size="xs" variant="ghost" onClick={() => setReview(0)}>
                        {t('Show all paths')}
                    </Button>
                </div>
            )}
            {missing.length > 0 && (
                <div className="py-1 text-muted-foreground">
                    {missing.map((k) => t(k)).join(' / ')} · {t('No protected lanes')}
                </div>
            )}
            <div className="cycle-grid">
                <span>{t('Cycle position')}</span>
                <div className="intervals">
                    {intervals.map(({ s, duration, start }) => (
                        <button
                            key={start}
                            title={t(s.phase) + ' · ' + seconds(duration) + ' s'}
                            aria-label={t(s.phase)}
                            aria-pressed={snapshot === s}
                            style={{ width: (duration / cycle) * 100 + '%' }}
                            onClick={() => goto(start)}
                        >
                            {seconds(duration)}
                        </button>
                    ))}
                </div>
                {tracks.map(({ key, name, color }) => (
                    <div className="contents" key={key}>
                        <span className="truncate">
                            <i style={{ background: lamp(color(snapshot)) }} />
                            {name}
                        </span>
                        <div className="intervals lamps">
                            {intervals.map(({ s, duration, start }) => (
                                <button
                                    key={start}
                                    data-color={color(s)}
                                    style={{
                                        width: (duration / cycle) * 100 + '%',
                                        background: lamp(color(s)),
                                    }}
                                    title={
                                        name + ' · ' + t(color(s)) + ' · ' + seconds(start) + ' s'
                                    }
                                    tabIndex={-1}
                                    onClick={() => goto(start)}
                                />
                            ))}
                        </div>
                    </div>
                ))}
                <div className="scrub">
                    <div
                        style={{
                            height: 24 + tracks.length * 18,
                            left: (100 * elapsed) / cycle + '%',
                        }}
                    />
                    <input
                        type="range"
                        aria-label={t('Cycle position')}
                        min={0}
                        max={Math.max(0, cycle - 0.1)}
                        step=".1"
                        value={Math.min(cycle - 0.1, elapsed)}
                        onChange={(e) => goto(Number(e.target.value))}
                    />
                </div>
            </div>
        </div>
    )
}
