import { useState } from 'react'
import { useQueries, useQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { ArrowRightLeft } from 'lucide-react'
import { Button } from '@/components/ui/button'
import {
    Dialog,
    DialogContent,
    DialogHeader,
    DialogTitle,
    DialogDescription,
    DialogTrigger,
} from '@/components/ui/dialog'
import { roadState, signalCycle } from '@/api/http'
import type { JunctionSignalSnapshot, JunctionTiming, RoadState, TurnOption } from '@/generated'
import type { WorkspaceData } from '@/shell/useWorkspace'
import { Choice, Numeric } from './Fields'
import { chain } from '@/road/chain'
import { wrap, travel, balance, bandwidth } from './progression'
import { movementColor } from './signalPreview'

type Stop = { id: number; station: number; turn: TurnOption; timing: JunctionTiming }
type Corridor = { name: string; route: Stop[]; returnRoute?: Stop[] }
function corridors(roads: RoadState, id: number, timings: Record<string, JunctionTiming>) {
    const selected = roads.junctions.find((j) => j.index === id)
    const options: Corridor[] = []
    for (const road of selected?.approaches ?? []) {
        const r = roads.roads.find((r) => r.id === road)
        if (!r || r.roundabout) continue
        const links = chain(roads.roads, r)
        const paths: Stop[][] = []
        for (const sign of [-1, 1]) {
            let base = 0,
                valid = true
            const route: Stop[] = []
            for (const { road: segment, reversed } of links) {
                const road = segment.id
                const side = reversed ? -sign : sign
                if (!(side < 0 ? segment.right : segment.left)) valid = false
                for (const j of roads.junctions) {
                    if (!j.signalized || !j.approaches.includes(road)) continue
                    const turn = j.movements
                        .filter(
                            (m) =>
                                m.allowed &&
                                m.permitted &&
                                m.from === road &&
                                m.to === road &&
                                m.approach &&
                                !m.left_only &&
                                Math.sign(m.lane) === side &&
                                m.visit === m.target_visit,
                        )
                        .sort((a, b) => Math.abs(a.lane) - Math.abs(b.lane))[0]
                    const pin = j.contacts.find(
                        (c) =>
                            c.road === road &&
                            c.incoming &&
                            c.lane === turn?.lane &&
                            c.visit === turn?.visit,
                    )
                    if (!turn || !pin || !timings[j.index] || route.some((o) => o.id === j.index)) {
                        valid = false
                        break
                    }
                    route.push({
                        id: j.index,
                        turn,
                        timing: timings[j.index],
                        station: base + (reversed ? segment.length - pin.station : pin.station),
                    })
                }
                base += segment.length
            }
            paths.push(valid ? route.sort((a, b) => sign * (b.station - a.station)) : [])
        }
        for (const [i, route] of paths.entries()) {
            if (route.length < 2) continue
            const other = paths[1 - i].slice().reverse()
            options.push({
                name:
                    links.map((l) => 'R' + l.road.id).join(' / ') +
                    ' · ' +
                    r.name +
                    ' · ' +
                    route[0].id +
                    ' → ' +
                    route.at(-1)!.id,
                route,
                returnRoute: route.every((v, j) => v.id === other[j]?.id) ? other : undefined,
            })
        }
    }
    return options
}
function windowFor(stop: Stop, program: JunctionSignalSnapshot[]) {
    let cycle = 0,
        mid = 0,
        width = 0
    const colors: { paint: string; start: number; end: number }[] = []
    for (const interval of program) {
        const seconds = interval.remaining_s ?? 0
        const color = movementColor(stop.turn, interval)
        if (seconds && color) {
            if (color === 'Green' && seconds > width) {
                mid = cycle + seconds / 2
                width = seconds
            }
            const paint =
                color === 'Green' ? '#098468' : color === 'Yellow' ? '#d69e37' : 'var(--muted)'
            colors.push({ paint, start: cycle, end: cycle + seconds })
        }
        cycle += seconds
    }
    return {
        stop,
        mid,
        cycle,
        width,
        background:
            'linear-gradient(to right,' +
            colors
                .map(
                    (c) =>
                        c.paint +
                        ' ' +
                        (100 * c.start) / cycle +
                        '% ' +
                        (100 * c.end) / cycle +
                        '%',
                )
                .join(',') +
            ')',
    }
}
export function Coordination({ data, id }: { data: WorkspaceData; id: number }) {
    const { t } = useTranslation()
    const [open, show] = useState(false)
    const [name, choose] = useState('')
    const [speed, setSpeed] = useState(40)
    const [dual, setDual] = useState(false),
        [reverseSpeed, setReverseSpeed] = useState(40)
    const project = data.active!
    const pid = project.project_id
    const { state, update, pending } = data.traffic
    const roads = useQuery({
        queryKey: ['road', pid, project.revision],
        queryFn: () => roadState(pid),
        staleTime: Infinity,
    })
    const options = roads.data && state ? corridors(roads.data, id, state.timings) : []
    const selected = options.find((o) => o.name === name) ?? options[0]
    const results = useQueries({
        queries:
            !open || !selected
                ? []
                : selected.route.map(({ id, timing }) => ({
                      queryKey: ['signal-program', pid, project.revision, id, timing],
                      queryFn: () => signalCycle(pid, id, timing),
                      staleTime: Infinity,
                      gcTime: 30000,
                  })),
    })
    if (!selected || !state) return null
    const { timings: existing, version } = state
    const frames = results.map((r, i) => windowFor(selected.route[i], r.data ?? []))
    const ready = frames.length > 0 && frames.every((f) => f.width > 0)
    const drift = ready && frames.some((w) => Math.abs(w.cycle - frames[0].cycle) > 0.001)
    const start = ready ? wrap(frames[0].mid + frames[0].stop.timing.offset_s, frames[0].cycle) : 0
    const reverse =
        selected.returnRoute?.map((stop, i) => windowFor(stop, results[i]?.data ?? [])) ?? []
    const available = ready && !drift && reverse.length > 0 && reverse.every((r) => r.width > 0)
    const both = dual && available
    const out = ready ? travel(frames, speed) : []
    const back = both ? travel(reverse, reverseSpeed, true) : []
    const optimum = both ? balance(frames, reverse, out, back, start) : undefined
    const rows = ready
        ? frames.map(({ stop, cycle, background, mid }, i) => {
              const distance = Math.abs(stop.station - frames[0].stop.station)
              const arrival = (optimum?.forward ?? start) + out[i]
              const current = stop.timing.offset_s
              const proposed =
                  optimum?.offsets[i] ??
                  (i === 0 ? current : wrap(Math.round((arrival - mid) * 10) / 10, cycle))
              return {
                  id: stop.id,
                  distance,
                  arrival,
                  background,
                  cycle,
                  current,
                  proposed,
                  reverse: optimum
                      ? { time: optimum.depart + back[i], background: reverse[i].background }
                      : undefined,
              }
          })
        : []
    const end =
        Math.max(0, ...rows.flatMap((r) => [r.arrival, r.reverse?.time ?? 0])) +
        Math.max(1, ...rows.map((r) => r.cycle))
    function band(group: typeof frames, times: number[]) {
        return (
            [
                bandwidth(
                    group,
                    times,
                    rows.map((r) => r.current),
                ),
                bandwidth(
                    group,
                    times,
                    rows.map((r) => r.proposed),
                ),
            ]
                .map((v) => v.toFixed(1))
                .join(' → ') + ' s'
        )
    }
    const changed = rows.some((r) => r.current !== r.proposed)
    function apply() {
        update(
            (plan) => {
                const timings = { ...plan.timings }
                for (const row of rows.slice(1))
                    timings[row.id] = { ...existing[row.id], offset_s: row.proposed }
                return { ...plan, timings }
            },
            () => show(false),
            version,
        )
    }
    return (
        <Dialog open={open} onOpenChange={show}>
            <DialogTrigger asChild>
                <Button variant="outline" size="xs" className="w-full mb-1">
                    <ArrowRightLeft />
                    {t('Signal coordination')}
                </Button>
            </DialogTrigger>
            <DialogContent className="sm:max-w-[850px] max-h-[90vh] gap-0 overflow-hidden rounded-md p-0">
                <DialogHeader className="border-b px-4 py-3 pr-10">
                    <DialogTitle className="text-sm">{t('Signal coordination')}</DialogTitle>
                    <DialogDescription className="text-xs">
                        {t('Corridor help')}
                    </DialogDescription>
                </DialogHeader>
                <div className="coordination flex min-h-0 flex-col">
                    <div className="max-h-[70vh] overflow-auto px-4 py-3">
                    <div className="grid grid-cols-[1.5fr_1fr] gap-4 mb-3">
                        <Choice
                            label={t('Corridor')}
                            choices={options.map((o) => o.name)}
                            value={selected.name}
                            set={choose}
                        />
                        <Numeric
                            label={t('Target speed')}
                            unit="km/h"
                            min={5}
                            max={120}
                            value={speed}
                            set={setSpeed}
                        />
                    </div>
                    <div className="flex items-center gap-3 mb-2">
                        <Button
                            size="xs"
                            variant={both ? 'secondary' : 'outline'}
                            aria-pressed={both}
                            disabled={!available}
                            onClick={() => setDual(!dual)}
                        >
                            <ArrowRightLeft />
                            {t('Two-way')}
                        </Button>
                        {both && (
                            <Numeric
                                label={t('Return speed')}
                                min={5}
                                max={120}
                                unit="km/h"
                                value={reverseSpeed}
                                set={setReverseSpeed}
                            />
                        )}
                        {ready && !drift && (
                            <span className="ml-auto font-mono">
                                {t('Green band')} ↗ {band(frames, out)}{' '}
                                {both && <> · ↙ {band(reverse, back)}</>}
                            </span>
                        )}
                    </div>
                    {ready && !available && !drift && (
                        <p className="field-note">{t('No return route')}</p>
                    )}
                    {ready ? (
                        <>
                            <div className="coord-row text-muted-foreground">
                                <span>{t('Junction')}</span>
                                <span>m</span>
                                <span>{t('Arrival')} · s</span>
                                <span className="flex justify-between">
                                    <span>0 s</span>
                                    <span>{t('Green windows')}</span>
                                    <span>{end.toFixed(1)} s</span>
                                </span>
                                <span>{t('Offset')} · s</span>
                            </div>
                            {rows.map((row) => (
                                <div key={row.id} className="coord-row font-mono">
                                    <span>#{row.id}</span>
                                    <span>{row.distance.toFixed(1)}</span>
                                    <span>
                                        {both ? '↗ ' : ''}
                                        {row.arrival.toFixed(1)}
                                        {row.reverse && (
                                            <>
                                                <br />↙ {row.reverse.time.toFixed(1)}
                                            </>
                                        )}
                                    </span>
                                    <div className="space-y-1">
                                        {[
                                            { time: row.arrival, background: row.background },
                                            ...(row.reverse ? [row.reverse] : []),
                                        ].map(({ time, background }, d) => (
                                            <div key={d} className="relative space-y-0.5">
                                                {[row.current, row.proposed].map((offset, i) => (
                                                    <div
                                                        key={i}
                                                        title={t(
                                                            i
                                                                ? 'Proposed offsets'
                                                                : 'Current offsets',
                                                        )}
                                                        className="h-3"
                                                        style={{
                                                            opacity: i ? 1 : 0.5,
                                                            backgroundImage: background,
                                                            backgroundSize:
                                                                (100 * row.cycle) / end + '% 100%',
                                                            backgroundPositionX:
                                                                (100 * wrap(offset, row.cycle)) /
                                                                    (end - row.cycle) +
                                                                '%',
                                                        }}
                                                    />
                                                ))}
                                                <div
                                                    className="absolute w-[2px] bg-foreground top-0 bottom-0"
                                                    style={{ left: (100 * time) / end + '%' }}
                                                />
                                            </div>
                                        ))}
                                    </div>
                                    <span>
                                        {row.current.toFixed(1)} → {row.proposed.toFixed(1)}
                                    </span>
                                </div>
                            ))}
                            <p className="text-muted-foreground mt-2">{t('Band legend')}</p>
                            {drift && (
                                <p className="text-amber-600 dark:text-amber-400 my-1">
                                    {t('Cycle drift')}
                                </p>
                            )}
                        </>
                    ) : (
                        <p>
                            {t(
                                results.some((q) => q.isLoading)
                                    ? 'Checking cycle'
                                    : 'No coordinated movement',
                            )}
                        </p>
                    )}
                    </div>
                    <div className="flex justify-end gap-2 border-t px-4 py-2.5">
                        <Button size="xs" variant="outline" onClick={() => show(false)}>
                            {t('Cancel')}
                        </Button>
                        <Button size="xs" disabled={pending || !changed} onClick={apply}>
                            {t('Apply offsets')}
                        </Button>
                    </div>
                </div>
            </DialogContent>
        </Dialog>
    )
}
