import { useLayoutEffect, useMemo, useRef, type ReactNode } from 'react'
import { Matrix4, Vector3, type Mesh, type InstancedMesh } from 'three'
import { useFrame, extend } from '@react-three/fiber'
import { MeshStandardNodeMaterial } from 'three/webgpu'
import {
    instanceIndex,
    mix,
    normalMap,
    positionWorld,
    smoothstep,
    texture,
    uniform,
    uv,
    varying,
    vec2,
    vec3,
} from 'three/tsl'
import type { StreetKit } from './streetAssets'
import { poolEdge } from './terrain'
import { sky } from './weather'
import { useCamera } from '@/store/camera'
import { toThree } from '@/lib/coords'
import type { MapProps } from './RoadNetworkMesh'
import { canvas, tile, sequence } from './textures'

type Detail = 'cover' | 'drain' | 'repair'
function grate() {
    const c = canvas(256)
    c.fillStyle = '#292c2e'
    c.fillRect(0, 0, 256, 256)
    c.fillStyle = '#52565a'
    c.fillRect(7, 7, 242, 242)
    c.fillStyle = '#15171a'
    for (let i = 0; i < 11; i++) for (const j of [20, 137]) c.fillRect(i * 20 + 21, j, 12, 99)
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
        let next = stations[0] + 13 + random() * 8
        for (let i = 1; i < stations.length && next < stations.at(-1)! - 11;) {
            // Long tangents may contain many sites between the same two samples.
            if (stations[i] < next || stations[i] <= stations[i - 1]) {
                i++
                continue
            }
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
                const matrix = new Matrix4()
                    .makeBasis(along, lateral, up)
                    .scale(new Vector3(width, height, 1))
                    .setPosition(origin.addScaledVector(up, 0.008))
                // The cover is a full-size Y-up mesh, the decals lie in local XY.
                if (kind === 'cover') matrix.multiply(new Matrix4().makeRotationX(Math.PI / 2))
                out[kind].push(matrix)
            }
            put('drain', 0.36, 0.78, 0.37)
            if (random() < 0.66) put('cover', w * 0.55, 1, 1)
            else
                put(
                    'repair',
                    w * (0.46 + random() * 0.27),
                    1.65 + random() * 1.32,
                    0.55 + random() * 0.42,
                )
        }
    }
    return out
}
function Details({
    kind,
    items,
    model,
    children,
}: {
    kind: Detail
    items: Matrix4[]
    model?: Mesh
    children?: ReactNode
}) {
    const ref = useRef<InstancedMesh>(null)
    const eye = useMemo(() => new Vector3(Infinity, 0, 0), [items])
    const at = useMemo(() => new Vector3(), [])
    useLayoutEffect(() => {
        const mesh = ref.current
        if (!mesh) return
        items.forEach((m, i) => mesh.setMatrixAt(i, m))
        mesh.instanceMatrix.needsUpdate = true
        mesh.computeBoundingSphere()
        eye.x = Infinity
    }, [eye, items, model])
    // Street-level drain covers use the complete machined mesh. Only a
    // handful can be resolved at the same time on a large road network.
    useFrame(({ camera }) => {
        const mesh = ref.current
        if (!mesh || kind !== 'cover' || items.length < 40 ||
            eye.distanceToSquared(camera.position) < 64) return
        eye.copy(camera.position)
        mesh.count = 0
        for (const m of items) {
            if (at.setFromMatrixPosition(m).distanceToSquared(eye) < 130 ** 2)
                mesh.setMatrixAt(mesh.count++, m)
        }
        mesh.instanceMatrix.needsUpdate = true
    })
    if (!items.length) return null
    return (
        <instancedMesh
            ref={ref}
            name={'street-' + kind}
            receiveShadow
            args={[model?.geometry, model?.material, items.length]}
        >
            {!model && <planeGeometry />}
            {children}
        </instancedMesh>
    )
}
const Surface = extend(MeshStandardNodeMaterial)
function Repairs({ kit, items }: { kit: StreetKit; items: Matrix4[] }) {
    const { wet, water, frost, nodes } = useMemo(() => {
        const wet = uniform(0),
            water = uniform(0),
            frost = uniform(0)
        const row = instanceIndex.mod(4).toFloat()
        const at = varying(vec2(uv().x, row.add(uv().y.mul(0.96).add(0.02)).mul(0.25)))
        const albedo = texture(kit.color, at)
        const surface = texture(kit.surface, at)
        // Let the underlying road shade standing water and deep snow.
        const pool = smoothstep(-0.12, 0.06, poolEdge(positionWorld.xz, water)).mul(
            smoothstep(0, 0.24, water),
        )
        const nodes = {
            colorNode: albedo.rgb.mul(0.34).mul(wet.mul(-0.48).add(1)),
            normalNode: normalMap(vec3(surface.xy, 1), vec2(0.74)),
            roughnessNode: mix(surface.b, 0.31, wet),
            opacityNode: albedo.a.mul(pool.oneMinus()).mul(smoothstep(0, 0.55, frost).oneMinus()),
        }
        return { wet, water, frost, nodes }
    }, [kit])
    useFrame(() => {
        if (!useCamera.getState().street) return
        wet.value = sky.road_wetness
        water.value = sky.puddle_cover
        frost.value = sky.snow_cover
    })
    return (
        <Details kind="repair" items={items}>
            <Surface
                {...nodes}
                transparent
                depthWrite={false}
                polygonOffset
                polygonOffsetFactor={-1}
                polygonOffsetUnits={-2}
            />
        </Details>
    )
}

export function RoadDetails({ view, center, kit }: MapProps & { kit?: StreetKit }) {
    const sites = useMemo(() => placement({ view, center }), [view, center])
    const map = useMemo(grate, [])
    useLayoutEffect(() => () => map.dispose(), [map])
    return (
        <>
            <Details kind="drain" items={sites.drain}>
                <meshStandardMaterial
                    map={map}
                    roughness={0.54}
                    metalness={0.42}
                    polygonOffset
                    polygonOffsetFactor={-1}
                    polygonOffsetUnits={-2}
                />
            </Details>
            {kit && <Details kind="cover" items={sites.cover} model={kit.cover} />}
            {kit && sites.repair.length > 0 && <Repairs kit={kit} items={sites.repair} />}
        </>
    )
}
