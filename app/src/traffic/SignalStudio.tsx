import { useUI } from '@/store/uiStore'
import { NumberInput } from '@/components/ui/number-input'
import { useState, useLayoutEffect, useEffect } from 'react'
import { useQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { Pause, Play, SkipForward, SkipBack, LocateFixed, Copy, RotateCcw } from 'lucide-react'
import { Switch } from '@/components/ui/switch'
import { Button } from '@/components/ui/button'
import type { JunctionTiming, JunctionSignalSnapshot, SignalColor } from '@/generated'
import { signalCycle, roadState } from '@/api/http'
import type { WorkspaceData } from '@/shell/useWorkspace'
import { navigate, selectJunction } from '@/store/camera'
import { diagnostic } from '@/i18n'
import { Choice, TimingFields } from './Fields'
import { useSignalPreview } from './signalPreview'
import './signal.css'

type Props = { data: WorkspaceData; id: number; timing: JunctionTiming }
function timingPatch({ data, id, timing }: Props) {
    return (value: Partial<JunctionTiming>) =>
        data.traffic.update((p) => ({
            ...p,
            timings: { ...p.timings, [id]: { ...(p.timings[id] ?? timing), ...value } },
        }))
}
function intervalField({ phase, timing }: JunctionSignalSnapshot) {
    if (phase.startsWith('AllRed')) return { key: 'all_red_s', min: 0, max: 5 }
    if (phase.endsWith('Yellow')) return { key: 'yellow_s', min: 1, max: 8 }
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
    return (
        <>
            <div className="flex items-center justify-between">
                <strong>
                    {t('Junction')} {id}
                </strong>
                <Button
                    size="icon-xs"
                    variant="ghost"
                    title={t('Focus')}
                    onClick={() => navigate('focus')}
                >
                    <LocateFixed />
                </Button>
            </div>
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
            <label>
                <span>{t('Right on red')}</span>
                <Switch
                    size="sm"
                    checked={timing.right_turn_on_red}
                    onCheckedChange={(right_turn_on_red) => patch({ right_turn_on_red })}
                />
            </label>
            <div className="field-note">{t('Signal preview help')}</div>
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
                        disabled={pending}
                        onClick={() => patch({ ...state.timings[from], offset_s: timing.offset_s })}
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

type Channel = keyof Pick<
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
function channels(v: JunctionTiming): Channel[] {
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
    useLayoutEffect(() => {
        useSignalPreview.setState({
            lights: snapshot ? { junction_signals: [snapshot] } : undefined,
            turns,
        })
        return () => useSignalPreview.setState({ lights: undefined, turns: undefined })
    }, [snapshot, turns])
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
                <span className="ml-auto truncate">{t(snapshot.phase)}</span>
                {playing ? (
                    <output>{(current.duration - (elapsed - current.start)).toFixed(1)} s</output>
                ) : (
                    <label className="phase-length">
                        {t('Interval duration')}
                        <NumberInput
                            key={snapshot.phase}
                            label={t('Interval duration')}
                            value={current.duration}
                            min={field.min}
                            max={field.max}
                            step={0.1}
                            disabled={data.traffic.pending}
                            set={(value) => patch({ [field.key]: value })}
                        />{' '}
                        s
                    </label>
                )}
            </header>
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
                            key={s.phase}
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
                {channels(timing).map((k) => (
                    <div className="contents" key={k}>
                        <span className="truncate">
                            <i style={{ background: lamp(snapshot[k]) }} />
                            {t(labels[k])}
                        </span>
                        <div className="intervals lamps">
                            {intervals.map(({ s, duration, start }) => (
                                <button
                                    key={s.phase}
                                    data-color={s[k]}
                                    style={{
                                        width: (duration / cycle) * 100 + '%',
                                        background: lamp(s[k]),
                                    }}
                                    title={
                                        t(labels[k]) +
                                        ' · ' +
                                        t(s[k]) +
                                        ' · ' +
                                        seconds(start) +
                                        ' s'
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
                            height: 24 + channels(timing).length * 18,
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
