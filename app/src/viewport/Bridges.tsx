import { useMemo } from 'react'
import { Box3, Euler, Matrix4, Quaternion, Triangle, Vector3 } from 'three'
import { toThree } from '@/lib/coords'
import { roadSections } from './cityBounds'
import type { MapProps, Layers } from './RoadNetworkMesh'

type Props = MapProps & Layers

// Derive the deck from matched section edges. Leave an unobstructed span
// wherever the projected pier footprint meets another road or footway.
function structure({ view, center, layers }: Props) {
    const ground = view.bounds_min.z - center.y
    const concrete: Matrix4[] = [],
        shadow: Matrix4[] = [],
        steel: Matrix4[] = []
    function beam(out: Matrix4[], a: Vector3, b: Vector3, height: number, width: number, dy = 0) {
        const d = b.clone().sub(a)
        const rot = new Euler(
            0,
            Math.atan2(-d.z, d.x),
            Math.atan2(d.y, Math.hypot(d.x, d.z)),
            'YXZ',
        )
        const origin = a.clone().lerp(b, 0.5)
        origin.y += dy
        out.push(
            new Matrix4().compose(
                origin,
                new Quaternion().setFromEuler(rot),
                new Vector3(d.length() + 0.012, height, width),
            ),
        )
    }
    const probe = new Box3(),
        triangle = new Triangle(),
        positions = layers[0].positions
    function blocked(p: Vector3, width: number) {
        // Cover the footing even when the road crosses at an oblique angle.
        const radius = Math.hypot(width * 0.15, 0.76) + 0.2
        probe.min.set(p.x - radius, ground - 1, p.z - radius)
        probe.max.set(p.x + radius, p.y - 1.25, p.z + radius)
        for (let i = 0; i < positions.length; i += 9) {
            triangle.a.fromArray(positions, i)
            triangle.b.fromArray(positions, i + 3)
            triangle.c.fromArray(positions, i + 6)
            if (probe.intersectsTriangle(triangle)) return true
        }
        return false
    }
    for (const section of roadSections(view.road_surfaces)) {
        if (
            !section.some(
                (s) =>
                    s.kind === 'driving' &&
                    s.inner_boundary.some((p) => p.z - view.bounds_min.z > 2.8),
            )
        )
            continue
        section.sort((a, b) => b.key.lane_id - a.key.lane_id)
        const first = section[0],
            last = section[section.length - 1]
        const left = first.key.lane_id > 0 ? first.outer_boundary : first.inner_boundary
        const right = last.key.lane_id < 0 ? last.outer_boundary : last.inner_boundary
        if (
            left.length !== right.length ||
            first.stations.some((s, i) => Math.abs(s - last.stations[i]) > 0.01)
        )
            continue
        let next = 0
        for (let i = 1; i < left.length; i++) {
            const a = toThree(left[i - 1]).sub(center),
                b = toThree(right[i - 1]).sub(center)
            const c = toThree(left[i]).sub(center),
                d = toThree(right[i]).sub(center)
            const p = a.clone().lerp(b, 0.5),
                q = c.clone().lerp(d, 0.5)
            if (Math.max(p.y, q.y) - ground < 0.15) continue
            const width = (a.distanceTo(b) + c.distanceTo(d)) / 2
            beam(concrete, p, q, 0.46, width + 0.12, -0.27)
            beam(shadow, p, q, 0.34, width * 0.82, -0.67)
            for (const [start, end] of [
                [a, c],
                [b, d],
            ]) {
                beam(concrete, start, end, 0.32, 0.25, 0.08)
                beam(steel, start, end, 0.08, 0.105, 1.12)
                beam(steel, start, end, 0.05, 0.08, 0.68)
                const count = Math.ceil(start.distanceTo(end) / 2.6)
                for (let j = 0; j < count; j++) {
                    const foot = start.clone().lerp(end, j / count)
                    beam(steel, foot, foot.clone().setY(foot.y + 0.9), 0.08, 0.08, 0.22)
                }
            }
            if (first.stations[i - 1] < next || p.y - ground < 1.65 || blocked(p, width)) continue
            next = first.stations[i - 1] + 19
            const across = (t: number) => a.clone().lerp(b, t)
            beam(concrete, across(0.13), across(0.87), 0.59, 1.65, -1.11)
            beam(
                concrete,
                across(0.37),
                across(0.63),
                p.y - ground - 1.32,
                1.18,
                -(p.y - ground + 1.32) / 2,
            )
            beam(shadow, across(0.35), across(0.65), 0.35, 1.52, ground - p.y + 0.15)
        }
    }
    return [concrete, shadow, steel]
}

export function Bridges({ view, center, layers }: Props) {
    const groups = useMemo(() => structure({ view, center, layers }), [view, center, layers])
    return (
        <group name="Bridges">
            {groups.map(
                (matrices, i) =>
                    matrices.length > 0 && (
                        <instancedMesh
                            key={i}
                            args={[undefined, undefined, matrices.length]}
                            castShadow
                            receiveShadow
                            ref={(batch) => {
                                if (!batch) return
                                matrices.forEach((matrix, j) => batch.setMatrixAt(j, matrix))
                                batch.instanceMatrix.needsUpdate = true
                                batch.computeBoundingSphere()
                            }}
                        >
                            <boxGeometry />
                            <meshStandardMaterial
                                color={['#b6b4ad', '#797c7d', '#677179'][i]}
                                roughness={i === 2 ? 0.42 : 0.86}
                                metalness={i === 2 ? 0.65 : 0}
                            />
                        </instancedMesh>
                    ),
            )}
        </group>
    )
}
