import { useMemo } from 'react'
import { DoubleSide, Line3, Vector3 } from 'three'
import { toMovara, toThree } from '@/lib/coords'
import type { Location, NetworkView } from '@/generated'
import { MapLabel } from './Labels'

export type WalkOverlayProps = {
    pick?: (point: Location) => void
    start?: Location
    destination?: Location | null
}

export function WalkOverlay({
    view,
    center,
    pick,
    start,
    destination,
}: WalkOverlayProps & { view: NetworkView; center: Vector3 }) {
    // One quad per sidewalk segment. Both triangles select the same centre line.
    const { positions, segments } = useMemo(() => {
        const vertices: number[] = []
        const segments: { line: Line3; key: Location['key'] }[] = []
        for (const s of view.road_surfaces) {
            if (s.kind !== 'sidewalk') continue
            const inner = s.inner_boundary.map((p) => toThree(p).sub(center))
            const outer = s.outer_boundary.map((p) => toThree(p).sub(center))
            const mid = inner.map((p, i) => p.clone().lerp(outer[i], 0.5))
            for (let i = 1; i < mid.length; i++) {
                for (const v of [
                    inner[i - 1],
                    outer[i - 1],
                    inner[i],
                    inner[i],
                    outer[i - 1],
                    outer[i],
                ])
                    vertices.push(v.x, v.y + 0.18, v.z)
                segments.push({ key: s.key, line: new Line3(mid[i - 1], mid[i]) })
            }
        }
        return { positions: new Float32Array(vertices), segments }
    }, [view, center])
    // Endpoints store horizontal coordinates. Recover the deck elevation by lane key.
    function marker(point: Location) {
        const pos = toThree({ ...point, z: 0 }).sub(center)
        let best = Infinity
        for (const { key, line } of segments) {
            if (
                key.road_id !== point.key.road_id ||
                key.section_index !== point.key.section_index ||
                key.lane_id !== point.key.lane_id ||
                !!key.opposite !== !!point.key.opposite
            )
                continue
            const { start: a, end: b } = line
            const dx = b.x - a.x,
                dz = b.z - a.z
            const t = Math.max(
                0,
                Math.min(1, ((pos.x - a.x) * dx + (pos.z - a.z) * dz) / (dx * dx + dz * dz || 1)),
            )
            const d = (pos.x - a.x - dx * t) ** 2 + (pos.z - a.z - dz * t) ** 2
            if (d < best) {
                pos.y = a.y + (b.y - a.y) * t + 0.18
                best = d
            }
        }
        return pos
    }
    return (
        <>
            {pick && (
                <mesh
                    renderOrder={85}
                    onClick={(ev) => {
                        if (ev.delta > 4 || ev.faceIndex == null) return
                        ev.stopPropagation()
                        const { key, line } = segments[Math.floor(ev.faceIndex / 2)]
                        const { x, y } = toMovara(
                            line.closestPointToPoint(ev.point, true, new Vector3()).add(center),
                        )
                        pick({ key, x, y })
                    }}
                >
                    <bufferGeometry>
                        <bufferAttribute attach="attributes-position" args={[positions, 3]} />
                    </bufferGeometry>
                    <meshBasicMaterial
                        color="#00b6a1"
                        transparent
                        opacity={0.72}
                        side={DoubleSide}
                        depthTest={false}
                        depthWrite={false}
                    />
                </mesh>
            )}
            {[start, destination].map(
                (p, i) =>
                    p && (
                        <MapLabel
                            key={i}
                            position={marker(p)}
                            className="rounded-full border border-white bg-[#05765e] px-1.5 font-mono font-bold text-white"
                            label={i ? 'B' : 'A'}
                        />
                    ),
            )}
        </>
    )
}
