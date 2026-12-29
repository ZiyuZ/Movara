import { create } from 'zustand'
import type {
    ApproachDirection,
    LaneKey,
    JunctionSignalSnapshot,
    TurnOption,
    WorldSnapshot,
} from '@/generated'
export type Lights = Pick<WorldSnapshot, 'junction_signals'> &
    Partial<Pick<WorldSnapshot, 'signals' | 'signal_controller'>>
type Preview = {
    playCycle?: (seconds: number, rate: 1 | 4) => void
    lights?: Lights
    turns?: TurnOption[]
    highlight?: TurnOption
    pair?: TurnOption[]
}
export const useSignalPreview = create<Preview>(() => ({}))
export function lightState(mode: string, snap?: WorldSnapshot) {
    return mode === 'traffic' ? useSignalPreview.getState().lights : snap
}
export const directions: ApproachDirection[] = ['North', 'South', 'East', 'West']
export const sameLane = (a: LaneKey, b: LaneKey) =>
    a.road_id === b.road_id &&
    a.section_index === b.section_index &&
    a.lane_id === b.lane_id &&
    !!a.opposite === !!b.opposite
export function approachLamp(
    j: JunctionSignalSnapshot,
    direction: ApproachDirection,
    leftOnly: boolean,
    lane?: LaneKey,
) {
    if (
        lane &&
        j.stage_index != null &&
        j.timing.stages[j.stage_index]?.held_lanes.some((k) => sameLane(k, lane))
    )
        return 'Red'
    if (leftOnly) return j.approach_left[directions.indexOf(direction)]
    switch (direction) {
        case 'North':
            return j.north_approach
        case 'South':
            return j.south_approach
        case 'East':
            return j.east_approach
        case 'West':
            return j.west_approach
    }
}
export function movementColor(m: TurnOption, j: JunctionSignalSnapshot) {
    if (!m.group || !m.allowed || !m.permitted) return
    if ((j.phasing_scheme === 'Custom' || j.phasing_scheme === 'SplitApproach') && m.approach)
        return approachLamp(j, m.approach, m.left_only, m.source_key)
    if (j.phasing_scheme === 'ProtectedLeft' && m.left_only)
        return m.group === 'NorthSouth' ? j.north_south_left : j.east_west_left
    return m.group === 'NorthSouth' ? j.north_south : j.east_west
}

export const laneLabel = (k: LaneKey) =>
    'R' +
    k.road_id +
    (k.section_index ? '·' + k.section_index : '') +
    '/' +
    k.lane_id +
    (k.opposite ? ' ↺' : '')
