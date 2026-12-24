import { create } from 'zustand'
import type { ScenarioEvent, Trigger, Vec2, Vec3 } from '@/generated'

export type Picking = 'hazard' | { trigger: Trigger; place: (center: Vec2) => void }
type Placement = {
    event?: ScenarioEvent
    dirty?: boolean
    picking?: Picking
    place?: (point: Vec3) => void
}
// The overlay lives in the canvas root, the draft belongs to its open editor.
export const usePlacement = create<Placement>(() => ({}))
