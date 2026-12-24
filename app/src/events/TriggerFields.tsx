import { useTranslation } from 'react-i18next'
import { Plus, Minus, Crosshair } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Numeric, Choice } from '@/traffic/Fields'
import type { Trigger, TargetRole, ZoneShape, Vec2 } from '@/generated'
import type { Picking } from './placement'
import { Switch } from '@/components/ui/switch'
import { firstRoad, condition, conditions, makeTrigger, type Context } from './model'

export function moveZone(shape: ZoneShape, center: Vec2): ZoneShape {
    if ('Circle' in shape) return { Circle: { ...shape.Circle, center } }
    if ('OrientedRectangle' in shape)
        return { OrientedRectangle: { ...shape.OrientedRectangle, center } }
    return shape
}

export function ZoneFields({
    shape,
    set,
    pick,
    active,
}: {
    shape: ZoneShape
    set: (s: ZoneShape) => void
    pick: () => void
    active: boolean
}) {
    const { t } = useTranslation()
    if ('Polygon' in shape) return <div className="field-note">{t('Imported condition')}</div>
    const circle = 'Circle' in shape ? shape.Circle : null
    const rect = 'OrientedRectangle' in shape ? shape.OrientedRectangle : null
    const center = 'Circle' in shape ? shape.Circle.center : shape.OrientedRectangle.center
    return (
        <>
            <Choice
                label={t('Zone shape')}
                choices={['Circle', 'Rectangle']}
                value={circle ? 'Circle' : 'Rectangle'}
                display={(s) => t(s)}
                set={(k) =>
                    set(
                        k === 'Circle'
                            ? { Circle: { center, radius_m: 10 } }
                            : {
                                  OrientedRectangle: {
                                      center,
                                      half_extents: { x: 10, y: 5 },
                                      yaw: 0,
                                  },
                              },
                    )
                }
            />
            <Button
                className="my-1 w-full"
                size="xs"
                variant="outline"
                aria-pressed={active}
                onClick={pick}
            >
                <Crosshair />
                {t(active ? 'Click on map' : 'Place zone')}
            </Button>
            {(['x', 'y'] as const).map((k) => (
                <Numeric
                    key={k}
                    label={k.toUpperCase()}
                    value={center[k]}
                    min={-1e7}
                    step={0.1}
                    unit="m"
                    set={(v) => set(moveZone(shape, { ...center, [k]: v }))}
                />
            ))}
            {circle && (
                <Numeric
                    label={t('Radius')}
                    min={0.1}
                    step={0.1}
                    unit="m"
                    value={circle.radius_m}
                    set={(radius_m) => set({ Circle: { center, radius_m } })}
                />
            )}
            {rect && (
                <>
                    {(['x', 'y'] as const).map((k) => (
                        <Numeric
                            key={k}
                            label={t(k === 'x' ? 'Zone length' : 'Zone width')}
                            min={0.1}
                            step={0.1}
                            unit="m"
                            value={rect.half_extents[k] * 2}
                            set={(v) =>
                                set({
                                    OrientedRectangle: {
                                        ...rect,
                                        half_extents: { ...rect.half_extents, [k]: v / 2 },
                                    },
                                })
                            }
                        />
                    ))}
                    <Numeric
                        label={t('Yaw angle')}
                        value={(rect.yaw * 180) / Math.PI}
                        min={-360}
                        max={360}
                        unit="°"
                        set={(v) =>
                            set({ OrientedRectangle: { ...rect, yaw: (v * Math.PI) / 180 } })
                        }
                    />
                </>
            )}
        </>
    )
}

export function JunctionField({
    ctx,
    id,
    set,
}: {
    ctx: Context
    id: number
    set: (id: number) => void
}) {
    const { t } = useTranslation()
    return (
        <Choice
            label={t('Junction')}
            choices={Array.from(ctx.junctions.keys(), String)}
            value={String(id)}
            set={(v) => set(Number(v))}
        />
    )
}

export function TriggerFields({
    value: v,
    ctx,
    previous,
    set,
    nested = false,
    picking,
    pick,
}: {
    value: Trigger
    ctx: Context
    previous: string[]
    set: (tr: Trigger) => void
    nested?: boolean
    picking?: Picking
    pick: (v: Picking) => void
}) {
    const { t } = useTranslation()
    const key = condition(v)
    const allowed = conditions.filter(
        (k) =>
            ((k !== 'NearJunction' && k !== 'SignalStateIs') || ctx.junctions.size > 0) &&
            (k !== 'AfterEvent' || previous.length > 0) &&
            (k !== 'Manual' || !nested || v === 'Manual') &&
            (k !== 'ReachRoadStation' || firstRoad(ctx) != null),
    )
    const field = (
        label: string,
        value: number,
        change: (n: number) => void,
        unit = 's',
        min = 0,
        max = 1e7,
    ) => (
        <Numeric
            label={t(label)}
            value={value}
            set={change}
            min={min}
            max={max}
            step={0.1}
            unit={unit}
        />
    )
    function fields() {
        if (v === 'Manual') return <div className="field-note">{t('Manual note')}</div>
        if ('AllOf' in v || 'AnyOf' in v || 'Not' in v) {
            const children = 'Not' in v ? [v.Not] : 'AllOf' in v ? v.AllOf : v.AnyOf
            const replace = (items: Trigger[]) =>
                set(
                    'Not' in v
                        ? { Not: items[0] }
                        : 'AllOf' in v
                          ? { AllOf: items }
                          : { AnyOf: items },
                )
            return (
                <div className="condition-group">
                    {children.map((child, i) => (
                        <section key={i}>
                            <div className="flex items-center justify-between text-muted-foreground">
                                <span>
                                    {t('Condition')} {i + 1}
                                </span>
                                <Button
                                    size="icon-xs"
                                    variant="ghost"
                                    aria-label={t('Remove condition')}
                                    onClick={() => {
                                        if (children.length === 1) set(child)
                                        else {
                                            const remaining = children.filter((_, j) => i !== j)
                                            if (remaining.length === 1) set(remaining[0])
                                            else replace(remaining)
                                        }
                                    }}
                                >
                                    <Minus />
                                </Button>
                            </div>
                            <TriggerFields
                                nested
                                value={child}
                                ctx={ctx}
                                previous={previous}
                                picking={picking}
                                pick={pick}
                                set={(tr) => replace(children.map((v, j) => (i === j ? tr : v)))}
                            />
                        </section>
                    ))}
                    {!('Not' in v) && (
                        <Button
                            size="xs"
                            variant="ghost"
                            onClick={() => replace([...children, { AfterDelay: { delay_s: 5 } }])}
                        >
                            <Plus />
                            {t('Add condition')}
                        </Button>
                    )}
                </div>
            )
        }
        if ('ReachRoadStation' in v) {
            const p = v.ReachRoadStation
            const roads = new Map<string, Set<number>>()
            for (const { kind, key } of ctx.surfaces ?? []) {
                if (kind !== 'driving') continue
                if (!roads.has(key.road_id)) roads.set(key.road_id, new Set())
                roads.get(key.road_id)?.add(key.lane_id)
            }
            const update = (fields: Partial<typeof p>) =>
                set({ ReachRoadStation: { ...p, ...fields } })
            return (
                <>
                    <Choice
                        label={t('Road ID')}
                        choices={Array.from(roads.keys())}
                        value={p.road_id}
                        set={(road_id) => update({ road_id, lane_id: null })}
                    />
                    <Choice
                        label={t('Lane ID')}
                        choices={['*', ...Array.from(roads.get(p.road_id) ?? [], String)]}
                        value={p.lane_id == null ? '*' : String(p.lane_id)}
                        display={(k) => (k === '*' ? t('Any lane') : k)}
                        set={(lane) => update({ lane_id: lane === '*' ? null : Number(lane) })}
                    />
                    {field('Road station', p.s_m, (s_m) => update({ s_m }), 'm')}
                    {field(
                        'Tolerance',
                        p.tolerance_m ?? 3,
                        (tolerance_m) => update({ tolerance_m }),
                        'm',
                    )}
                </>
            )
        }
        if ('AtTime' in v)
            return (
                <>
                    {field('Time', v.AtTime.time_s, (time_s) => set({ AtTime: { time_s } }))}
                    {v.AtTime.time_s < ctx.now && (
                        <div className="field-note">{t('Time already reached')}</div>
                    )}
                </>
            )
        if ('AfterDelay' in v)
            return field('Delay', v.AfterDelay.delay_s, (delay_s) =>
                set({ AfterDelay: { delay_s } }),
            )
        if ('AfterEvent' in v) {
            const p = v.AfterEvent
            return (
                <>
                    <Choice
                        label={t('Predecessor')}
                        choices={previous}
                        value={p.event_id}
                        set={(event_id) => set({ AfterEvent: { ...p, event_id } })}
                    />
                    <Choice
                        label={t('Event phase')}
                        choices={['Triggered', 'Completed', 'Skipped'] as const}
                        value={p.phase ?? 'Completed'}
                        display={(s) => t(s)}
                        set={(phase) => set({ AfterEvent: { ...p, phase } })}
                    />
                    {field('Delay', p.delay_s ?? 0, (delay_s) =>
                        set({ AfterEvent: { ...p, delay_s } }),
                    )}
                </>
            )
        }
        if ('EnterZone' in v || 'LeaveZone' in v) {
            const zone = 'EnterZone' in v ? v.EnterZone : v.LeaveZone
            const update = (patch: Partial<typeof zone>) =>
                set(
                    'EnterZone' in v
                        ? { EnterZone: { ...zone, ...patch } }
                        : { LeaveZone: { ...zone, ...patch } },
                )
            const z = zone.z_range
            return (
                <>
                    <ZoneFields
                        shape={zone.shape}
                        active={typeof picking === 'object' && picking.trigger === v}
                        pick={() =>
                            pick({
                                trigger: v,
                                place: (center) => update({ shape: moveZone(zone.shape, center) }),
                            })
                        }
                        set={(shape) => update({ shape })}
                    />
                    <label>
                        <span>{t('Height range')}</span>
                        <Switch
                            aria-label={t('Height range')}
                            checked={!!z}
                            onCheckedChange={(on) =>
                                update({
                                    z_range: on ? [ctx.origin.z - 2, ctx.origin.z + 2] : null,
                                })
                            }
                        />
                    </label>
                    {z && (
                        <>
                            {field(
                                'Minimum Z',
                                z[0],
                                (low) => update({ z_range: [low, z[1]] }),
                                'm',
                                -1e5,
                                z[1],
                            )}
                            {field(
                                'Maximum Z',
                                z[1],
                                (high) => update({ z_range: [z[0], high] }),
                                'm',
                                z[0],
                            )}
                        </>
                    )}
                </>
            )
        }
        if ('NearJunction' in v) {
            const p = v.NearJunction
            return (
                <>
                    <JunctionField
                        ctx={ctx}
                        id={p.junction_id}
                        set={(junction_id) => set({ NearJunction: { ...p, junction_id } })}
                    />
                    {field(
                        'Radius',
                        p.radius_m,
                        (radius_m) => set({ NearJunction: { ...p, radius_m } }),
                        'm',
                        0.1,
                    )}
                </>
            )
        }
        if ('TraveledDistance' in v)
            return field(
                'Distance',
                v.TraveledDistance.distance_m,
                (distance_m) => set({ TraveledDistance: { ...v.TraveledDistance, distance_m } }),
                'm',
                0.1,
            )
        if ('SpeedRange' in v)
            return (
                <>
                    {field(
                        'Minimum speed',
                        v.SpeedRange.min_mps ?? 0,
                        (min_mps) => set({ SpeedRange: { ...v.SpeedRange, min_mps } }),
                        'm/s',
                        0,
                        v.SpeedRange.max_mps ?? 1e4,
                    )}
                    {field(
                        'Speed ceiling',
                        v.SpeedRange.max_mps ?? 0,
                        (n) =>
                            set({
                                SpeedRange: {
                                    ...v.SpeedRange,
                                    max_mps: n ? Math.max(n, v.SpeedRange.min_mps ?? 0) : null,
                                },
                            }),
                        'm/s',
                    )}
                </>
            )
        if ('StandstillDuration' in v)
            return (
                <>
                    {field(
                        'Duration',
                        v.StandstillDuration.duration_s,
                        (duration_s) =>
                            set({ StandstillDuration: { ...v.StandstillDuration, duration_s } }),
                        's',
                        0.1,
                    )}
                    {field(
                        'Speed threshold',
                        v.StandstillDuration.speed_threshold_mps,
                        (speed_threshold_mps) =>
                            set({
                                StandstillDuration: {
                                    ...v.StandstillDuration,
                                    speed_threshold_mps,
                                },
                            }),
                        'm/s',
                    )}
                </>
            )
        if ('SignalStateIs' in v) {
            const p = v.SignalStateIs
            return (
                <>
                    <JunctionField
                        ctx={ctx}
                        id={p.junction_id}
                        set={(junction_id) => set({ SignalStateIs: { ...p, junction_id } })}
                    />
                    <Choice
                        label={t('Signal group')}
                        choices={['NorthSouth', 'EastWest'] as const}
                        value={p.direction}
                        display={(x) => t(x)}
                        set={(direction) => set({ SignalStateIs: { ...p, direction } })}
                    />
                    <Choice
                        label={t('Signal color')}
                        choices={['Red', 'Yellow', 'Green'] as const}
                        value={p.state}
                        display={(x) => t(x)}
                        set={(state) => set({ SignalStateIs: { ...p, state } })}
                    />
                </>
            )
        }
        if ('WeatherMatches' in v) {
            const p = v.WeatherMatches
            const change = (patch: Partial<typeof p>) => set({ WeatherMatches: { ...p, ...patch } })
            return (
                <>
                    {field(
                        'Min precipitation',
                        (p.min_precip ?? 0) * 100,
                        (n) => change({ min_precip: n / 100 }),
                        '%',
                        0,
                        100,
                    )}
                    {field(
                        'Minimum wetness',
                        (p.min_road_wetness ?? 0) * 100,
                        (n) => change({ min_road_wetness: n / 100 }),
                        '%',
                        0,
                        100,
                    )}
                    {field(
                        'Visibility limit',
                        p.max_visibility_m ?? 0,
                        (n) => change({ max_visibility_m: n || null }),
                        'm',
                    )}
                </>
            )
        }
        if ('TimeHeadway' in v || 'TimeToCollision' in v || 'RelativeDistance' in v) {
            const p =
                'TimeHeadway' in v
                    ? v.TimeHeadway
                    : 'TimeToCollision' in v
                      ? v.TimeToCollision
                      : v.RelativeDistance
            function update(other: TargetRole) {
                if (v === 'Manual') return
                if ('TimeHeadway' in v) set({ TimeHeadway: { ...v.TimeHeadway, other } })
                if ('TimeToCollision' in v)
                    set({ TimeToCollision: { ...v.TimeToCollision, other } })
                if ('RelativeDistance' in v)
                    set({ RelativeDistance: { ...v.RelativeDistance, other } })
            }
            const id =
                typeof p.other === 'object' && 'EntityById' in p.other ? p.other.EntityById : null
            return (
                <>
                    <Choice
                        label={t('Relative to')}
                        value={id != null ? 'EntityById' : 'LeadVehicle'}
                        choices={['EntityById', 'LeadVehicle']}
                        display={(k) => t(k)}
                        set={(k) => update(k === 'EntityById' ? { EntityById: 2 } : 'LeadVehicle')}
                    />
                    {id != null && (
                        <Numeric
                            label={t('Participant ID')}
                            min={1}
                            value={id}
                            set={(n) => update({ EntityById: n })}
                        />
                    )}
                    {'TimeHeadway' in v
                        ? field(
                              'Time headway',
                              v.TimeHeadway.max_thw_s,
                              (max_thw_s) => set({ TimeHeadway: { ...v.TimeHeadway, max_thw_s } }),
                              's',
                              0.1,
                          )
                        : 'TimeToCollision' in v
                          ? field(
                                'TTC',
                                v.TimeToCollision.max_ttc_s,
                                (max_ttc_s) =>
                                    set({ TimeToCollision: { ...v.TimeToCollision, max_ttc_s } }),
                                's',
                                0.1,
                            )
                          : field(
                                'Distance',
                                v.RelativeDistance.max_distance_m,
                                (max_distance_m) =>
                                    set({
                                        RelativeDistance: { ...v.RelativeDistance, max_distance_m },
                                    }),
                                'm',
                                0.1,
                            )}
                </>
            )
        }
        return <div className="field-note">{t('Imported condition')}</div>
    }
    return (
        <>
            {!nested && <h4>{t('Trigger')}</h4>}
            {key && (
                <Choice
                    label={t('Condition')}
                    value={key}
                    choices={allowed}
                    display={(k) => t(k)}
                    set={(k) => set(makeTrigger(k, ctx, previous, v))}
                />
            )}
            {fields()}
        </>
    )
}
