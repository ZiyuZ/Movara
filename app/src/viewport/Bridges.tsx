import { useEffect, useMemo } from 'react'
import {
    DataTexture,
    Euler,
    LinearFilter,
    LinearMipmapLinearFilter,
    Matrix4,
    Quaternion,
    SRGBColorSpace,
    Vector3,
} from 'three'
import { toThree } from '@/lib/coords'
import { deckSpans, pierCheck, railLimits } from './bridgeClearance'
import { roadSections } from './cityBounds'
import type { MapProps, Layers } from './RoadNetworkMesh'

type Props = MapProps & Layers & { grade?: number; markPiers?: boolean; customBridges?: string[] }

function hazardStripes() {
    const pixels = new Uint8Array(256 * 128 * 4)
    for (let y = 0; y < 128; y++) {
        for (let x = 0; x < 256; x++) {
            const i = (y * 256 + x) * 4
            const stripe = y > 6 && y < 121 && (Math.abs(x - 128) + y) % 64 < 32
            pixels.set(stripe ? [249, 182, 39, 255] : [45, 47, 45, 255], i)
        }
    }
    const texture = new DataTexture(pixels, 256, 128)
    texture.colorSpace = SRGBColorSpace
    texture.magFilter = LinearFilter
    texture.minFilter = LinearMipmapLinearFilter
    texture.generateMipmaps = true
    texture.needsUpdate = true
    return texture
}

// Derive the deck from matched section edges. Leave an unobstructed span
// wherever the projected pier footprint meets another road or footway.
function structure({ view, center, layers, grade = view.bounds_min.z, markPiers, customBridges }: Props) {
    const ground = grade - center.y
    const concrete: Matrix4[] = [],
        shadow: Matrix4[] = [],
        steel: Matrix4[] = [],
        markings: Matrix4[] = []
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
    let blocked: ReturnType<typeof pierCheck> | undefined
    const gores = view.pavement_marks.filter((mark) => mark.kind === 'gore')
    const custom = new Set(customBridges)
    for (const section of roadSections(view.road_surfaces)) {
        if (custom.has(section[0].key.road_id)) continue
        if (
            !section.some(
                (s) => s.kind === 'driving' && s.inner_boundary.some((p) => p.z - grade > 2.8),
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
        blocked ??= pierCheck(layers[0].positions, ground)
        const limits = [left, right].map((edge) => railLimits(edge, first.stations, gores))
        const spans = deckSpans(left, right, first.stations, limits.flat())
        let next = 0
        for (let k = 1; k < spans.length; k++) {
            const j0 = spans[k - 1],
                i = spans[k]
            const a = toThree(left[j0]).sub(center),
                b = toThree(right[j0]).sub(center)
            const c = toThree(left[i]).sub(center),
                d = toThree(right[i]).sub(center)
            const p = a.clone().lerp(b, 0.5),
                q = c.clone().lerp(d, 0.5)
            if (Math.max(p.y, q.y) - ground < 0.15) continue
            const width = (a.distanceTo(b) + c.distanceTo(d)) / 2
            beam(concrete, p, q, 0.46, width + 0.12, -0.27)
            beam(shadow, p, q, 0.49, width * 0.84, -0.735)
            for (const [side, [start, end]] of [
                [a, c],
                [b, d],
            ].entries()) {
                const [lo, hi] = limits[side]
                const mid = 0.5 * (first.stations[j0] + first.stations[i])
                if (mid < lo || mid > hi) continue
                beam(concrete, start, end, 0.69, 0.29, 0.23)
                beam(steel, start, end, 0.08, 0.105, 1.12)
                beam(steel, start, end, 0.05, 0.08, 0.81)
                const count = Math.ceil(start.distanceTo(end) / 2.6)
                for (let j = 0; j < count; j++) {
                    const foot = start.clone().lerp(end, j / count)
                    beam(steel, foot, foot.clone().setY(foot.y + 0.56), 0.08, 0.08, 0.56)
                }
            }
            if (first.stations[j0] < next || p.y - ground < 1.65 || blocked(p, width)) continue
            next = first.stations[j0] + 19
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
            if (markPiers && p.y - ground > 3.4) {
                beam(markings, across(0.369), across(0.631), 1.32, 1.21, ground - p.y + 1.06)
                // Keep the deep part of each haunch above the vehicle envelope.
                if (p.y - ground > 8.5) {
                    for (const side of [-1, 1]) {
                        const outer = across(0.5 + side * 0.32)
                        const inner = across(0.5 + side * 0.095)
                        outer.y -= 1.36
                        inner.y -= 2.95
                        beam(concrete, inner, outer, 0.81, 1.16)
                    }
                }
            }
        }
    }
    return [concrete, shadow, steel, markings]
}

export function Bridges({ view, center, layers, grade, markPiers, customBridges }: Props) {
    const groups = useMemo(
        () => structure({ view, center, layers, grade, markPiers, customBridges }),
        [view, center, layers, grade, markPiers, customBridges],
    )
    const stripes = useMemo(() => (markPiers ? hazardStripes() : undefined), [markPiers])
    useEffect(() => () => stripes?.dispose(), [stripes])
    return (
        <group name="Bridges">
            {groups.map(
                (matrices, i) =>
                    matrices.length > 0 && (
                        <instancedMesh
                            key={i}
                            args={[undefined, undefined, matrices.length]}
                            castShadow={i < 2}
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
                                color={['#b6b4ad', '#848783', '#a0a9ab', '#ffffff'][i]}
                                map={i === 3 ? stripes : null}
                                roughness={i === 2 ? 0.42 : 0.86}
                                metalness={i === 2 ? 0.65 : 0}
                            />
                        </instancedMesh>
                    ),
            )}
        </group>
    )
}
