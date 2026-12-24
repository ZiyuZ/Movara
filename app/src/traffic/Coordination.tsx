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
import { movementColor } from './signalPreview'

type Stop = { id: number; station: number; turn: TurnOption; timing: JunctionTiming }
type Corridor = { name: string; route: Stop[] }
function corridors(roads: RoadState, id: number, timings: Record<string, JunctionTiming>) {
    const selected = roads.junctions.find((j) => j.index === id)
    const options: Corridor[] = []
    for (const road of selected?.approaches ?? []) {
        const r = roads.roads.find((r) => r.id === road)
        if (!r || r.roundabout) continue
        for (const sign of [-1, 1]) {
            const route: Stop[] = []
            for (const j of roads.junctions) {
                if (!j.signalized || !j.approaches.includes(road)) continue
                const turn = j.movements.find(
                    (m) =>
                        m.allowed &&
                        m.from === road &&
                        m.to === road &&
                        m.approach &&
                        !m.left_only &&
                        Math.sign(m.lane) === sign &&
                        m.visit === m.target_visit,
                )
                const pin = j.contacts.find(
                    (c) =>
                        c.road === road &&
                        c.incoming &&
                        c.lane === turn?.lane &&
                        c.visit === turn?.visit,
                )
                // A missing through movement breaks continuity, even if both ends have a signal.
                if (!turn || !pin || !timings[j.index]) {
                    route.length = 0
                    break
                }
                route.push({ id: j.index, station: pin.station, turn, timing: timings[j.index] })
            }
            if (route.length < 2) continue
            route.sort((a, b) => sign * (b.station - a.station))
            options.push({
                name:
                    'R' +
                    road +
                    ' · ' +
                    r.name +
                    ' · ' +
                    route[0].id +
                    ' → ' +
                    route[route.length - 1].id,
                route,
            })
        }
    }
    return options
}
const wrap = (t: number, cycle: number) => ((t % cycle) + cycle) % cycle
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
    const rows = ready
        ? frames.map(({ stop, cycle, background, mid }, i) => {
              const distance = Math.abs(stop.station - frames[0].stop.station)
              const arrival = start + (distance * 3.6) / speed
              const current = stop.timing.offset_s
              const proposed = i === 0 ? current : Math.round(wrap(arrival - mid, cycle) * 10) / 10
              return { id: stop.id, distance, arrival, background, cycle, current, proposed }
          })
        : []
    const end = (rows.at(-1)?.arrival ?? 0) + Math.max(1, ...rows.map((r) => r.cycle))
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
            <DialogContent className="sm:max-w-[850px] max-h-[90vh] overflow-y-auto gap-3">
                <DialogHeader>
                    <DialogTitle>{t('Signal coordination')}</DialogTitle>
                    <DialogDescription>{t('Corridor help')}</DialogDescription>
                </DialogHeader>
                <div className="coordination">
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
                                    <span>{row.arrival.toFixed(1)}</span>
                                    <div className="relative space-y-1">
                                        {[row.current, row.proposed].map((offset, i) => (
                                            <div
                                                key={i}
                                                title={t(
                                                    i ? 'Proposed offsets' : 'Current offsets',
                                                )}
                                                className="h-3"
                                                style={{
                                                    opacity: i ? 1 : 0.5,
                                                    backgroundImage: row.background,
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
                                            style={{ left: (100 * row.arrival) / end + '%' }}
                                        />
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
                    <div className="flex justify-end gap-1 mt-3">
                        <Button size="xs" variant="ghost" onClick={() => show(false)}>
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
