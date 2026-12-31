import { approachLamp, type Lights } from '@/traffic/signalPreview'
import { useMemo } from 'react'
import type { ThreeEvent } from '@react-three/fiber'
import { signalIndex } from '@/lib/signals'
import { DoubleSide } from 'three'
import type { JunctionTiming, SignalLane, SignalMarker3D } from '@/generated'
import { toThree } from '@/lib/coords'
import { selectJunction } from '@/store/camera'
import { useUI } from '@/store/uiStore'
import type { MapProps } from './RoadNetworkMesh'
// A head keeps its symbol throughout the cycle, including red and clearance.
// A permissive right turn shares the round indication, even on a dedicated lane.
export function lampFace(s: SignalMarker3D, lane?: SignalLane, timing?: JunctionTiming) {
    if (lane?.left_turn_only) return 'turn'
    if (lane?.right_turn_only && timing?.right_turn_on_red === false) return 'right'
    if (lane?.through_only && (
        timing?.phasing_scheme === 'ProtectedLeft' ||
        s.approach_lanes?.some(l => l.left_turn_only || (l.right_turn_only && timing?.right_turn_on_red === false)) ||
        timing?.stages.some(stage => stage.held_lanes.length)
    )) return 'through'
    return 'round'
}

export function phase(
    s: SignalMarker3D,
    id: number | undefined,
    snap?: Lights,
    leftOnly = false,
    lane?: import('@/generated').LaneKey,
) {
    if (!snap || !s.dynamic || !s.signal_group) return
    const j = snap.junction_signals.find((j) => j.junction_id === id)
    if (j?.phasing_scheme === 'ProtectedLeft' && leftOnly)
        return s.signal_group === 'NorthSouth' ? j.north_south_left : j.east_west_left
    if (j?.phasing_scheme === 'SplitApproach' || j?.phasing_scheme === 'Custom') {
        const direction =
            s.approach ??
            (s.signal_group === 'NorthSouth'
                ? Math.sin(s.heading) > 0
                    ? 'South'
                    : 'North'
                : Math.cos(s.heading) > 0
                  ? 'West'
                  : 'East')
        return approachLamp(j, direction, leftOnly, lane)
    }
    const pair = j ?? snap.signals
    if (!pair) return
    return s.signal_group === 'NorthSouth' ? pair.north_south : pair.east_west
}
export function pick(e: ThreeEvent<MouseEvent>, id: number | undefined) {
    if (id === undefined) return
    if (e.delta > 4) return
    e.stopPropagation()
    selectJunction(id, e.nativeEvent.detail)
}
export function useSignals({ view, center }: MapProps) {
    const points = useMemo(
        () =>
            Object.entries(view.junction_centers).map(([id, p]) => ({
                id: Number(id),
                p: toThree(p).sub(center),
            })),
        [view, center],
    )
    const fixtures = useMemo(
        () =>
            signalIndex(view).fixtures.map(({ s, id, index }) => {
                const p = toThree(s.position).sub(center)
                p.y -= s.z_offset
                return { s, p, id, index, height: s.z_offset > 0 ? s.z_offset : 3.35 }
            }),
        [view, center],
    )
    return { points, fixtures }
}
export function Junctions({ view, center, highlight }: MapProps & { highlight: boolean }) {
    const junctionId = useUI((s) => s.junctionId)
    const { points } = useSignals({ view, center })
    return (
        <>
            {points.map(({ p, id }) => (
                <mesh key={id} position={p} rotation-x={-Math.PI / 2} onClick={(e) => pick(e, id)}>
                    <circleGeometry args={[8, 32]} />
                    <meshBasicMaterial visible={false} />
                </mesh>
            ))}
            {highlight && junctionId !== undefined && view.junction_centers[junctionId] && (
                <mesh
                    position={toThree(view.junction_centers[junctionId]).sub(center)}
                    rotation-x={-Math.PI / 2}
                    renderOrder={5}
                >
                    <ringGeometry args={[7.9, 8.1, 64]} />
                    <meshBasicMaterial
                        transparent
                        opacity={0.86}
                        depthTest={false}
                        color="#20fede"
                        side={DoubleSide}
                    />
                </mesh>
            )}
        </>
    )
}
