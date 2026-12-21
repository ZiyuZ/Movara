import { useLayoutEffect, useMemo } from 'react'
import { Matrix4, Vector3 } from 'three'
import { toThree } from '@/lib/coords'
import type { MapProps } from './RoadNetworkMesh'
import { canvas, tile, sequence } from './textures'

type Detail = 'cover' | 'drain' | 'repair'
function ironwork(kind: Detail) {
    const c = canvas(256)
    c.fillStyle = '#292c2e'
    if (kind === 'cover') {
        c.beginPath()
        c.arc(128, 128, 125, 0, Math.PI * 2)
        c.clip()
        c.fillRect(0, 0, 256, 256)
        for (const r of [117, 103, 33]) {
            c.beginPath()
            c.arc(128, 128, r, 0, Math.PI * 2)
            c.lineWidth = 6
            c.strokeStyle = '#626364'
            c.stroke()
        }
        c.fillStyle = '#555755'
        for (let x = -96; x <= 96; x += 16)
            for (let y = -96; y <= 96; y += 16)
                if (Math.hypot(x, y) < 92 && Math.hypot(x, y) > 40)
                    c.fillRect(x + 123, y + 123, 10, 10)
    } else if (kind === 'drain') {
        c.fillRect(0, 0, 256, 256)
        c.fillStyle = '#52565a'
        c.fillRect(7, 7, 242, 242)
        c.fillStyle = '#15171a'
        for (let i = 0; i < 11; i++) for (const j of [20, 137]) c.fillRect(i * 20 + 21, j, 12, 99)
    } else {
        const rnd = sequence(923)
        c.fillStyle = '#393e45'
        c.fillRect(4, 4, 248, 248)
        for (let i = 0; i < 16000; i++) {
            c.fillStyle = rnd() > 0.5 ? '#596069' : '#292d32'
            c.fillRect(rnd() * 256, rnd() * 256, 1.5, 1.5)
        }
    }
    return tile(c)
}

// Plane decals use the local lane grade and crossfall. Keep them away from
// junctions, walking surfaces, road markings and the ends of short sections.
function placement({ view, center }: MapProps) {
    const out: Record<Detail, Matrix4[]> = { cover: [], repair: [], drain: [] }
    const random = sequence(42)
    const lanes = view.road_surfaces.filter(
        (s) => s.kind === 'driving' && !s.key.opposite && !s.is_junction_lane,
    )
    const keys = new Set(
        lanes.map(({ key: k }) => [k.road_id, k.section_index, k.lane_id].join('/')),
    )
    const exclusion = [...view.crosswalks, ...view.pavement_marks].map((m) => ({
        point: toThree(m.center).sub(center),
        radius: m.length * 0.5 + 2,
    }))
    for (const s of lanes) {
        const { key: k, stations, outer_boundary: b, inner_boundary: a } = s
        const outer = !keys.has(
            [k.road_id, k.section_index, k.lane_id + Math.sign(k.lane_id)].join('/'),
        )
        if (!outer) continue
        let next = 13 + random() * 8
        for (let i = 1; i < stations.length && next < stations.at(-1)! - 11; i++) {
            if (stations[i] < next) continue
            const t = (next - stations[i - 1]) / (stations[i] - stations[i - 1])
            next += 31 + random() * 14
            const p = toThree(b[i - 1])
                .lerp(toThree(b[i]), t)
                .sub(center)
            const across = toThree(a[i - 1])
                .lerp(toThree(a[i]), t)
                .sub(center)
                .sub(p)
            const w = across.length()
            if (w < 2.8) continue
            const along = toThree(b[i])
                .sub(toThree(b[i - 1]))
                .normalize()
            const up = along.clone().cross(across).normalize()
            if (up.y < 0) up.negate()
            const lateral = up.clone().cross(along)
            function put(kind: Detail, offset: number, width: number, height: number) {
                const origin = p.clone().addScaledVector(across, offset / w)
                if (exclusion.some((e) => origin.distanceTo(e.point) < e.radius)) return
                out[kind].push(
                    new Matrix4()
                        .makeBasis(along, lateral, up)
                        .scale(new Vector3(width, height, 1))
                        .setPosition(origin.addScaledVector(up, 0.008)),
                )
            }
            put('drain', 0.36, 0.78, 0.37)
            if (random() < 0.66) put('cover', w * 0.55, 0.72, 0.72)
            else put('repair', w * 0.58, 1.65, 0.98)
        }
    }
    return out
}
function Decals({ kind, items }: { kind: Detail; items: Matrix4[] }) {
    const map = useMemo(() => ironwork(kind), [kind])
    useLayoutEffect(() => () => map.dispose(), [map])
    return (
        <instancedMesh
            name={'road-' + kind}
            args={[undefined, undefined, items.length]}
            receiveShadow
            onUpdate={(mesh) => {
                items.forEach((m, i) => mesh.setMatrixAt(i, m))
                mesh.instanceMatrix.needsUpdate = true
                mesh.computeBoundingSphere()
            }}
        >
            <planeGeometry />
            <meshStandardMaterial
                map={map}
                roughness={kind === 'repair' ? 0.91 : 0.54}
                metalness={kind === 'repair' ? 0 : 0.42}
                alphaTest={0.5}
                polygonOffset
                polygonOffsetFactor={-1}
                polygonOffsetUnits={-2}
            />
        </instancedMesh>
    )
}
export function RoadDetails({ view, center }: MapProps) {
    const sites = useMemo(() => placement({ view, center }), [view, center])
    return (['drain', 'cover', 'repair'] as const).map(
        (kind) => sites[kind].length > 0 && <Decals key={kind} kind={kind} items={sites[kind]} />,
    )
}
