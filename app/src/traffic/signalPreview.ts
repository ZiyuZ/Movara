import { create } from 'zustand'
import type {
    ApproachDirection,
    JunctionSignalSnapshot,
    TurnOption,
    WorldSnapshot,
} from '@/generated'
export type Lights = Pick<WorldSnapshot, 'junction_signals'> &
    Partial<Pick<WorldSnapshot, 'signals'>>
type Preview = {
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
export function approachLamp(
    j: JunctionSignalSnapshot,
    direction: ApproachDirection,
    leftOnly: boolean,
) {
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
    if (!m.group || !m.allowed) return
    if ((j.phasing_scheme === 'Custom' || j.phasing_scheme === 'SplitApproach') && m.approach)
        return approachLamp(j, m.approach, m.left_only)
    if (j.phasing_scheme === 'ProtectedLeft' && m.left_only)
        return m.group === 'NorthSouth' ? j.north_south_left : j.east_west_left
    return m.group === 'NorthSouth' ? j.north_south : j.east_west
}
