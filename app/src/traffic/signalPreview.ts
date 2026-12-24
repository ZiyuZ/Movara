import { create } from 'zustand'
import type { JunctionSignalSnapshot, TurnOption, WorldSnapshot } from '@/generated'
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
export function movementColor(m: TurnOption, j: JunctionSignalSnapshot) {
    if (!m.group || !m.allowed) return
    if (j.phasing_scheme === 'SplitApproach' && m.approach) {
        return {
            North: j.north_approach,
            South: j.south_approach,
            East: j.east_approach,
            West: j.west_approach,
        }[m.approach]
    }
    if (j.phasing_scheme === 'ProtectedLeft' && m.left_only)
        return m.group === 'NorthSouth' ? j.north_south_left : j.east_west_left
    return m.group === 'NorthSouth' ? j.north_south : j.east_west
}
