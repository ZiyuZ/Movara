import type {
    RoadSurface,
    EnvironmentState,
    EventAction,
    ScenarioEvent,
    TargetSelector,
    Trigger,
    Vec3,
    PhasingScheme,
} from '@/generated'

export type Context = {
    surfaces?: RoadSurface[]
    weather: Record<string, EnvironmentState>
    junctions: Map<number, PhasingScheme>
    origin: Vec3
    ids: string[]
    now: number
}
export const actions = [
    'SuddenCross',
    'CrossFromSide',
    'CutIn',
    'HardBrake',
    'SpawnHazard',
    'WeatherTransition',
    'SignalOverride',
] as const
export const conditions = [
    'AtTime',
    'AfterDelay',
    'Manual',
    'AfterEvent',
    'EnterZone',
    'LeaveZone',
    'NearJunction',
    'ReachRoadStation',
    'TraveledDistance',
    'SpeedRange',
    'StandstillDuration',
    'RelativeDistance',
    'TimeToCollision',
    'TimeHeadway',
    'SignalStateIs',
    'WeatherMatches',
    'AllOf',
    'AnyOf',
    'Not',
] as const
export type Effect = (typeof actions)[number]
export type Condition = (typeof conditions)[number]
export function effect(a: EventAction) {
    return actions.find((k) => k in a)!
}
export function condition(t: Trigger) {
    return t === 'Manual' ? 'Manual' : conditions.find((k) => k in t)
}
export function role(a: EventAction): TargetSelector {
    if ('SuddenCross' in a)
        return { role: 'RoadsidePedestrianOrCyclist', resolution: 'ExistingOrSpawn' }
    if ('CutIn' in a)
        return {
            role: { AdjacentVehicle: { side: a.CutIn.side } },
            filter: { ahead_only: true },
            resolution: 'ExistingOrSpawn',
        }
    if ('HardBrake' in a) return { role: 'LeadVehicle', resolution: 'ExistingOrSpawn' }
    return { role: 'WorldLocation' }
}
export function action(k: Effect, ctx: Context): EventAction {
    switch (k) {
        case 'CrossFromSide':
            return {
                CrossFromSide: {
                    side: 'Right',
                    cyclist: true,
                    ahead_distance_m: 18,
                    speed_mps: 4.5,
                },
            }
        case 'SuddenCross':
            return { SuddenCross: { speed_mps: 3 } }
        case 'CutIn':
            return { CutIn: { side: 'Either' } }
        case 'HardBrake':
            return { HardBrake: { decel_mps2: 5, target_speed_mps: 0, hold_s: 3 } }
        case 'SpawnHazard':
            return { SpawnHazard: { kind: 'Cone', ahead_distance_m: 18 } }
        case 'WeatherTransition':
            return { WeatherTransition: { transition_s: 5, target: ctx.weather.Rain } }
        case 'SignalOverride':
            return {
                SignalOverride: {
                    junction_id: Array.from(ctx.junctions.keys())[0],
                    override_mode: 'HoldAllRed',
                    duration_s: 5,
                },
            }
    }
}
export function makeTrigger(
    k: Condition,
    ctx: Context,
    previous: string[],
    current: Trigger,
): Trigger {
    const junction_id = Array.from(ctx.junctions.keys())[0]
    const { x, y } = ctx.origin
    const zone = { shape: { Circle: { center: { x, y }, radius_m: 12 } } }
    switch (k) {
        case 'Manual':
            return 'Manual'
        case 'AtTime':
            return { AtTime: { time_s: Math.ceil(ctx.now) + 10 } }
        case 'AfterDelay':
            return { AfterDelay: { delay_s: 5 } }
        case 'AfterEvent':
            return { AfterEvent: { event_id: previous[0], phase: 'Completed', delay_s: 1 } }
        case 'EnterZone':
            return { EnterZone: zone }
        case 'LeaveZone':
            return { LeaveZone: zone }
        case 'ReachRoadStation':
            return { ReachRoadStation: { road_id: firstRoad(ctx) ?? '', s_m: 10, tolerance_m: 3 } }
        case 'AllOf':
        case 'AnyOf': {
            const list =
                current !== 'Manual' && 'AllOf' in current
                    ? current.AllOf
                    : current !== 'Manual' && 'AnyOf' in current
                      ? current.AnyOf
                      : [
                            current === 'Manual'
                                ? { AtTime: { time_s: Math.ceil(ctx.now) + 10 } }
                                : current,
                            { SpeedRange: { min_mps: 1 } },
                        ]
            return k === 'AllOf' ? { AllOf: list } : { AnyOf: list }
        }
        case 'Not':
            return { Not: current === 'Manual' ? { SpeedRange: { min_mps: 1 } } : current }
        case 'NearJunction':
            return { NearJunction: { junction_id, radius_m: 30 } }
        case 'TraveledDistance':
            return { TraveledDistance: { distance_m: 50 } }
        case 'SpeedRange':
            return { SpeedRange: { min_mps: 8 } }
        case 'StandstillDuration':
            return { StandstillDuration: { duration_s: 3, speed_threshold_mps: 0.2 } }
        case 'RelativeDistance':
            return { RelativeDistance: { other: 'LeadVehicle', max_distance_m: 20 } }
        case 'TimeToCollision':
            return { TimeToCollision: { other: 'LeadVehicle', max_ttc_s: 3 } }
        case 'TimeHeadway':
            return { TimeHeadway: { other: 'LeadVehicle', max_thw_s: 2 } }
        case 'SignalStateIs':
            return { SignalStateIs: { junction_id, direction: 'NorthSouth', state: 'Red' } }
        case 'WeatherMatches':
            return { WeatherMatches: { min_precip: 0.4 } }
    }
}
export function unique(base: string, ids: string[]) {
    let i = 1
    while (ids.includes(base + ' ' + i)) i++
    return base + ' ' + i
}
export function newEvent(id: string, trigger: Trigger): ScenarioEvent {
    const action = { SuddenCross: { speed_mps: 3 } }
    return { id, trigger, target: role(action), action, max_fires: 1 }
}
export function due(t: Trigger) {
    if (t === 'Manual') return
    if ('AtTime' in t) return t.AtTime.time_s
    if ('AfterDelay' in t) return t.AfterDelay.delay_s
}
export function firstRoad(ctx: Context) {
    return ctx.surfaces?.find((s) => s.kind === 'driving' && !s.is_junction_lane)?.key.road_id
}
export function leaves(t: Trigger): Exclude<Trigger, 'Manual'>[] {
    if (t === 'Manual') return []
    if ('AllOf' in t) return t.AllOf.flatMap(leaves)
    if ('AnyOf' in t) return t.AnyOf.flatMap(leaves)
    if ('Not' in t) return leaves(t.Not)
    return [t]
}
function references(trigger: Trigger) {
    return leaves(trigger).flatMap((v) => ('AfterEvent' in v ? [v.AfterEvent.event_id] : []))
}
// A rename and all references to it belong to one undoable plan edit.
export function rename(t: Trigger, from: string, to: string): Trigger {
    if (t === 'Manual') return t
    if ('AfterEvent' in t && t.AfterEvent.event_id === from)
        return { AfterEvent: { ...t.AfterEvent, event_id: to } }
    if ('AllOf' in t) return { AllOf: t.AllOf.map((v) => rename(v, from, to)) }
    if ('AnyOf' in t) return { AnyOf: t.AnyOf.map((v) => rename(v, from, to)) }
    if ('Not' in t) return { Not: rename(t.Not, from, to) }
    return t
}
export function dependents(events: ScenarioEvent[], id?: string) {
    const blocked = new Set<string>()
    if (id == null) return blocked
    blocked.add(id)
    while (true) {
        const before = blocked.size
        for (const e of events)
            if (references(e.trigger).some((key) => blocked.has(key))) blocked.add(e.id)
        if (before === blocked.size) break
    }
    return blocked
}
