import { useTranslation } from 'react-i18next'
import { ArrowDown, ArrowUp, MapPin, Trash2 } from 'lucide-react'
import { Button } from '@/components/ui/button'
import type { FlowStop, Location } from '@/generated'
import { navigate } from '@/store/camera'
import { Choice, Numeric } from './Fields'
import { Headsign } from './Headsign'
import type { Editor } from './Workspace'

const key = ({ key: lane, x, y }: Location) =>
    [lane.road_id, lane.section_index, lane.lane_id, !!lane.opposite, x, y].join('/')

export function ServiceStops({
    editor,
    bus,
    stops = [],
    update,
}: {
    editor: Editor
    bus: boolean
    stops?: FlowStop[]
    update: (points: FlowStop[]) => void
}) {
    const { t } = useTranslation()
    const places = new Map<string, FlowStop>()
    function add(at: Location, name?: string, seconds = 15) {
        const id = key(at)
        if (!places.has(id))
            places.set(id, {
                at,
                seconds,
                name:
                    name ||
                    'R' + at.key.road_id + ' · ' + Math.round(at.x) + ' / ' + Math.round(at.y),
            })
    }
    for (const f of editor.plan?.flows ?? []) {
        for (const point of f.stops ?? []) add(point.at, point.name || f.name, point.seconds)
    }
    for (const car of editor.plan?.population.vehicles ?? []) {
        for (const point of car.stops ?? []) add(point.at, point.name || car.name, point.seconds)
        if (car.curb_stop) add(car.start, car.name, car.curb_stop.seconds)
    }
    for (const site of editor.state?.curb_sites ?? []) {
        if (site.rule.kind !== 'no_stopping') add(site.start)
    }
    for (const point of stops) add(point.at, point.name, point.seconds)
    const move = (index: number, other: number) => {
        const next = [...stops]
        next[index] = stops[other]
        next[other] = stops[index]
        update(next)
    }
    const display = (id: string) => places.get(id)?.name ?? t('Choose a stop')
    return (
        <>
            {stops.map(({ at, seconds, name, next_headsign }, i) => (
                <div className="grid gap-1 border-l-2 pl-2" key={key(at) + '@' + i}>
                    <div className="flex items-center gap-1">
                        <span className="truncate text-xs font-medium" title={name}>
                            {i + 1}. {name || display(key(at))}
                        </span>
                        <Button
                            size="xs"
                            variant="ghost"
                            className="ml-auto"
                            aria-label={t('Earlier stop')}
                            disabled={!i}
                            onClick={() => move(i, i - 1)}
                        >
                            <ArrowUp />
                        </Button>
                        <Button
                            size="xs"
                            variant="ghost"
                            aria-label={t('Later stop')}
                            disabled={i + 1 === stops.length}
                            onClick={() => move(i, i + 1)}
                        >
                            <ArrowDown />
                        </Button>
                        <Button
                            size="xs"
                            variant="ghost"
                            aria-label={t('Remove point')}
                            onClick={() => update(stops.filter((_, j) => j !== i))}
                        >
                            <Trash2 />
                        </Button>
                    </div>
                    <Numeric
                        label={t('Dwell time')}
                        min={0}
                        max={86400}
                        value={seconds}
                        unit={seconds ? 's' : undefined}
                        hint={t('Pass through')}
                        set={(n) =>
                            update(
                                stops.map((s, j) =>
                                    j === i
                                        ? {
                                              ...s,
                                              seconds: n,
                                              next_headsign: n ? next_headsign : undefined,
                                          }
                                        : s,
                                ),
                            )
                        }
                    />
                    {bus && seconds > 0 && (
                        <Headsign
                            terminal
                            value={next_headsign}
                            set={(text) =>
                                update(
                                    stops.map((s, j) =>
                                        j === i ? { ...s, next_headsign: text } : s,
                                    ),
                                )
                            }
                        />
                    )}
                    <Button
                        size="xs"
                        variant="outline"
                        onClick={() => navigate('focus', { x: at.x, y: at.y, z: 0 }, 55)}
                    >
                        <MapPin />
                        {t('Locate stop')} · R{at.key.road_id} / {at.key.lane_id}
                    </Button>
                </div>
            ))}
            {places.size > 0 && (
                <Choice
                    label={t('Add stop')}
                    value="none"
                    choices={['none', ...places.keys()]}
                    display={display}
                    set={(id) => {
                        const item = places.get(id)
                        if (item) update([...stops, item])
                    }}
                />
            )}
        </>
    )
}
