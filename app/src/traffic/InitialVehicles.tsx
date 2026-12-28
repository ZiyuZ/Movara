import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Line3, Vector3 } from 'three'
import { Plus, Trash2 } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { HelpTip } from '@/components/ui/help-tip'
import { unique } from '@/events/model'
import { navigate } from '@/store/camera'
import type { WorkspaceData } from '@/shell/useWorkspace'
import type {
    Location,
    PlacedVehicle,
    RoadSurface,
    TrafficLaneOption,
    VehicleModel,
} from '@/generated'
import { Choice, Numeric } from './Fields'
import { laneLabel, sameLane } from './signalPreview'
import { ServiceStops } from './ServiceStops'
import { Headsign } from './Headsign'

export const models: (VehicleModel | 'Auto')[] = [
    'Auto',
    'CaoCao60',
    'D1',
    'Gl8',
    'QinPlusEV',
    'ModelY',
    'Model3',
    'Su7',
    'Passat',
    'Xingyuan',
    'HigerA10',
]

function approach(lane: TrafficLaneOption, surfaces: RoadSurface[]) {
    const s = surfaces.find((r) => sameLane(lane.key, r.key))
    if (!s) return
    const points = s.travel_path
        ? s.travel_path.map((p) => new Vector3().copy(p))
        : s.inner_boundary.map((p, i) => new Vector3().copy(p).lerp(s.outer_boundary[i], 0.5))
    if (points.length < 2) return
    if (points[0].distanceTo(lane.start) > points[points.length - 1].distanceTo(lane.start))
        points.reverse()
    const lines = points.slice(1).map((p, i) => new Line3(points[i], p))
    const length = lines.reduce((n, l) => n + l.distance(), 0)
    if (length < 6) return
    function at(distance: number) {
        for (const l of lines) {
            if (l.distance() > 0 && distance <= l.distance())
                return l.at(distance / l.distance(), new Vector3())
            distance -= l.distance()
        }
        return points[points.length - 1]
    }
    function station(p: Location) {
        let best = Infinity,
            start = 0,
            result = 0
        for (const l of lines) {
            const spot = l.closestPointToPoint(
                new Vector3(p.x, p.y, l.start.z),
                true,
                new Vector3(),
            )
            const delta = Math.hypot(spot.x - p.x, spot.y - p.y)
            if (delta < best) {
                best = delta
                result = start + l.start.distanceTo(spot)
            }
            start += l.distance()
        }
        return Math.round(result * 100) / 100
    }
    const { road_id, section_index, lane_id, opposite } = lane.key
    return {
        key: lane.key,
        label: 'R' + road_id + '·' + section_index + '/' + lane_id + (opposite ? ' ↺' : ''),
        length,
        at,
        station,
    }
}

function Itinerary({
    editor,
    car,
    patch,
}: {
    editor: WorkspaceData['traffic']
    car: PlacedVehicle
    patch: (delta: Partial<PlacedVehicle>) => void
}) {
    const { t } = useTranslation()
    const [open, setOpen] = useState(false)
    const exits = editor.state?.exits ?? []
    return (
        <details onToggle={(ev) => setOpen(ev.currentTarget.open)}>
            <summary className="cursor-pointer">
                {t('Exit lane')} · {car.exit ? laneLabel(car.exit) : t('Auto')}
                {car.stops?.length ? ' · ' + car.stops.length : ''}
            </summary>
            {open && (
                <div className="grid gap-2 py-1">
                    <Choice
                        label={t('Exit lane')}
                        choices={['Auto', ...exits.map((l) => laneLabel(l.key))]}
                        value={car.exit ? laneLabel(car.exit) : 'Auto'}
                        display={(v) => (v === 'Auto' ? t('Auto') : v)}
                        set={(v) => {
                            const exit = exits.find((l) => laneLabel(l.key) === v)
                            patch(exit ? { exit: exit.key } : { exit: null, stops: undefined })
                        }}
                    />
                    {car.exit && (
                        <ServiceStops
                            editor={editor}
                            bus={car.model === 'HigerA10'}
                            stops={car.stops}
                            update={(points) =>
                                patch({ stops: points.length ? points : undefined })
                            }
                        />
                    )}
                </div>
            )}
        </details>
    )
}

export function InitialVehicles({ data }: { data: WorkspaceData }) {
    const { t } = useTranslation()
    const [shown, show] = useState(false)
    const e = data.traffic
    const entries = e.state?.entries,
        surfaces = data.network.data?.road_surfaces
    const lanes = useMemo(
        () =>
            shown && entries && surfaces
                ? entries.map((l) => approach(l, surfaces)).filter((l) => l != null)
                : [],
        [shown, entries, surfaces],
    )
    const cars = e.plan?.population.vehicles ?? []
    const [entry, choose] = useState('')
    const [offset, move] = useState(10)
    const [speed, pace] = useState(10)
    const selected = lanes.find((l) => l.label === entry) ?? lanes[0]
    function change(edit: (list: PlacedVehicle[]) => PlacedVehicle[]) {
        e.update((p) => ({
            ...p,
            population: { ...p.population, vehicles: edit(p.population.vehicles) },
        }))
    }
    const start = (lane: NonNullable<typeof selected>, s: number) => {
        const { x, y } = lane.at(s)
        return { key: lane.key, x, y }
    }
    return (
        <details className="my-2" onToggle={(ev) => show(ev.currentTarget.open)}>
            <summary className="cursor-pointer">
                <span className="inline-flex items-center gap-1">
                    {t('Vehicles at start')} · {cars.length}
                    <HelpTip label={t('Placement note')} />
                </span>
            </summary>
            <fieldset disabled={e.pending} inert={e.pending}>
                {shown &&
                    cars.map((car, i) => {
                        const l = lanes.find((l) => sameLane(car.start.key, l.key))
                        function patch(delta: Partial<PlacedVehicle>) {
                            change((list) =>
                                list.map((c) => (c.name === car.name ? { ...c, ...delta } : c)),
                            )
                        }
                        return (
                            <div className="border-b py-1" key={car.name}>
                                <div className="flex items-center justify-between">
                                    <Button
                                        size="xs"
                                        variant="ghost"
                                        onClick={() =>
                                            navigate(
                                                'focus',
                                                l?.at(l.station(car.start)) ?? {
                                                    ...car.start,
                                                    z: 0,
                                                },
                                                38,
                                            )
                                        }
                                    >
                                        #{i + 1} {car.name} · {l?.label ?? car.start.key.road_id}
                                    </Button>
                                    <Button
                                        size="icon-xs"
                                        aria-label={t('Delete')}
                                        variant="ghost"
                                        onClick={() =>
                                            change((list) =>
                                                list.filter((c) => c.name !== car.name),
                                            )
                                        }
                                    >
                                        <Trash2 />
                                    </Button>
                                </div>
                                {l && (
                                    <Numeric
                                        label={t('From entry')}
                                        min={0}
                                        max={l.length}
                                        value={l.station(car.start)}
                                        unit="m"
                                        step={0.1}
                                        set={(v) => patch({ start: start(l, v) })}
                                    />
                                )}
                                <Choice
                                    label={t('Vehicle model')}
                                    value={car.model ?? 'Auto'}
                                    choices={models}
                                    display={(value) => t(value)}
                                    set={(model) =>
                                        patch({
                                            model: model === 'Auto' ? undefined : model,
                                            headsign:
                                                model === 'HigerA10' ? car.headsign : undefined,
                                            stops:
                                                model === 'HigerA10'
                                                    ? car.stops
                                                    : car.stops?.map((s) => ({
                                                          ...s,
                                                          next_headsign: undefined,
                                                      })),
                                        })
                                    }
                                />
                                {car.model === 'HigerA10' && (
                                    <Headsign
                                        value={car.headsign}
                                        set={(headsign) => patch({ headsign })}
                                    />
                                )}
                                {!car.curb_stop && (
                                    <Numeric
                                        label={t('Initial speed')}
                                        unit="m/s"
                                        value={car.speed_mps}
                                        max={75}
                                        step={0.1}
                                        set={(speed_mps) => patch({ speed_mps })}
                                    />
                                )}
                                <Itinerary editor={e} car={car} patch={patch} />
                            </div>
                        )
                    })}
                {selected && (
                    <>
                        <Choice
                            label={t('Entry lane')}
                            value={selected.label}
                            choices={lanes.map((l) => l.label)}
                            set={choose}
                        />
                        <Numeric
                            label={t('From entry')}
                            value={Math.min(offset, selected.length - 3)}
                            min={3}
                            max={selected.length - 3}
                            unit="m"
                            step={0.1}
                            set={move}
                        />
                        <Numeric
                            label={t('Initial speed')}
                            unit="m/s"
                            value={speed}
                            max={75}
                            step={0.1}
                            set={pace}
                        />
                        <Button
                            size="xs"
                            variant="outline"
                            className="w-full"
                            onClick={() => {
                                const s = Math.min(offset, selected.length - 3)
                                change((list) => [
                                    ...list,
                                    {
                                        name: unique(
                                            t('Vehicle'),
                                            list.map((c) => c.name),
                                        ),
                                        start: start(selected, s),
                                        speed_mps: speed,
                                        curb_stop: null,
                                        exit: null,
                                    },
                                ])
                                navigate('focus', selected.at(s), 38)
                            }}
                        >
                            <Plus />
                            {t('Add vehicle')}
                        </Button>
                    </>
                )}
            </fieldset>
        </details>
    )
}
