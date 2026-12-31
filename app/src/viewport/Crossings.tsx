import { lightState, type Lights } from '@/traffic/signalPreview'
import { initInstanceColors } from './instanceUpdates'
import { wornInk, type groundNodes } from './terrain'
import { MeshBasicNodeMaterial } from 'three/webgpu'
import { attribute, fwidth, vec3 } from 'three/tsl'
import { useLayoutEffect, useMemo, useRef } from 'react'
import { extend, useFrame } from '@react-three/fiber'
import { Color, DoubleSide, InstancedMesh, Object3D, type Vector3 } from 'three'
import type { Crosswalk3D, NetworkView } from '@/generated'
import { toThree } from '@/lib/coords'
import { useUI } from '@/store/uiStore'
import { frameBuffer } from '@/store/frameBuffer'
import { edges, offset } from './surfaces'
import { pick } from './signals'

function path(c: Crosswalk3D) {
    return c.centerline?.length
        ? c.centerline
        : [
              offset(c.center, c.heading, -c.length / 2, 0),
              offset(c.center, c.heading, c.length / 2, 0),
          ]
}
function geometry(view: NetworkView, center: Vector3) {
    const position: number[] = [],
        station: number[] = []
    for (const c of view.crosswalks) {
        const points = path(c)
        const [a, b] = edges(points, c.width)
        let s = 0
        for (let i = 1; i < points.length; i++) {
            const p = points[i - 1],
                q = points[i]
            const next = s + Math.hypot(q.x - p.x, q.y - p.y, q.z - p.z)
            for (const v of [a[i - 1], a[i], b[i - 1], b[i - 1], a[i], b[i]])
                position.push(...toThree(v).sub(center).toArray())
            station.push(s, next, s, s, next, next)
            s = next
        }
    }
    return { position: new Float32Array(position), station: new Float32Array(station) }
}
export function crossingLamps(view: NetworkView, center: Vector3) {
    const lamps = []
    for (const [i, c] of view.crosswalks.entries()) {
        const points = path(c)
        if (c.signal_junction_id != null)
            for (const side of [-1, 1]) {
                const end = points[side === 1 ? points.length - 1 : 0]
                const p = offset(end, c.heading, side * 0.32, side * (c.width / 2 + 0.12))
                const post = view.street_posts?.crossings[i]?.[side === 1 ? 1 : 0]
                if (view.street_posts && !post) continue
                lamps.push({
                    heading: c.heading + (side < 0 ? Math.PI : 0),
                    p: toThree(post ?? p).sub(center),
                    id: c.signal_junction_id,
                    group: c.signal_group,
                })
            }
    }
    return lamps
}
export function walkColor(l: ReturnType<typeof crossingLamps>[number], snap?: Lights) {
    const j = snap?.junction_signals.find((j) => j.junction_id === l.id)
    return l.group === 'NorthSouth' ? j?.walk_north_south : j?.walk_east_west
}
// Integrate each pixel's footprint along the strip, converging to mean coverage at distance.
const Basic = extend(MeshBasicNodeMaterial)
function stripeCoverage(width: number) {
    const v = attribute('station', 'float').sub((1 - width) / 2)
    const w = fwidth(v).max(0.001)
    const integral = (x: typeof v) => x.floor().mul(width).add(x.fract().min(width))
    return integral(v.add(w.mul(0.5)))
        .sub(integral(v.sub(w.mul(0.5))))
        .div(w)
        .saturate()
}
// One metre pitch. GB 5768.3-2009 §4.9.3 and AWV MOW 2019/2 §3.1.
const coverage = stripeCoverage(0.4)
const belgianCoverage = stripeCoverage(0.5)
const ink = vec3(0.63, 0.67, 0.71)
const worn = ink.mul(wornInk())
const red = new Color('#ff3747').multiplyScalar(2),
    green = new Color('#0beb90').multiplyScalar(2),
    unlit = new Color('#91a2b4')
export function Crossings({
    view,
    center,
    street,
    country,
    radiance,
    darkness,
}: {
    radiance?: ReturnType<typeof groundNodes>['radiance']
    darkness?: ReturnType<typeof groundNodes>['darkness']
    view: NetworkView
    center: Vector3
    street: boolean
    country?: string
}) {
    const paint = useMemo(
        () => (radiance && darkness ? worn.mul(radiance.add(darkness.mul(-0.83).add(1))) : worn),
        [radiance, darkness],
    )
    const lamps = useMemo(() => crossingLamps(view, center), [view, center])
    const { position, station } = useMemo(() => geometry(view, center), [view, center])
    const housing = useRef<InstancedMesh>(null),
        lens = useRef<InstancedMesh>(null)
    useLayoutEffect(() => {
        if (lens.current) initInstanceColors(lens.current)
    }, [lamps, street])
    const obj = useMemo(() => new Object3D(), [])
    useFrame(({ camera, size }) => {
        if (!housing.current || !lens.current) return
        const mode = useUI.getState().mode
        const snap = lightState(
            mode,
            mode === 'drive' || mode === 'simulate' ? frameBuffer.latest()?.snapshot : undefined,
        )
        const px =
            (2 * ('isOrthographicCamera' in camera ? 1 : camera.position.y)) /
            (size.height * camera.projectionMatrix.elements[5])
        const width = Math.max(0.46, px * 5)
        for (let i = 0; i < lamps.length; i++) {
            const { p, heading } = lamps[i]
            const color = walkColor(lamps[i], snap)
            obj.rotation.y = heading
            obj.position.copy(p)
            obj.position.y += 0.19
            obj.scale.set(width, 0.05, width)
            obj.updateMatrix()
            housing.current.setMatrixAt(i, obj.matrix)
            obj.position.y += 0.05
            obj.scale.set(width * 0.78, 0.045, width * 0.74)
            obj.updateMatrix()
            lens.current.setMatrixAt(i, obj.matrix)
            lens.current.setColorAt(i, !color ? unlit : color === 'Green' ? green : red)
        }
        for (const mesh of [housing.current, lens.current])
            if (mesh) mesh.instanceMatrix.needsUpdate = true
        housing.current.boundingSphere = null
        if (lens.current.instanceColor) lens.current.instanceColor.needsUpdate = true
    })
    return (
        <>
            <mesh renderOrder={2}>
                <bufferGeometry>
                    <bufferAttribute attach="attributes-position" args={[position, 3]} />
                    <bufferAttribute attach="attributes-station" args={[station, 1]} />
                </bufferGeometry>
                <Basic
                    key={Number(street) + (country ?? '')}
                    colorNode={street ? paint : ink}
                    opacityNode={country === 'BE' ? belgianCoverage : coverage}
                    side={DoubleSide}
                    transparent
                    depthWrite={false}
                    polygonOffset
                    polygonOffsetFactor={-3}
                    polygonOffsetUnits={-5}
                />
            </mesh>
            {!street && lamps.length > 0 && (
                <>
                    <instancedMesh
                        ref={housing}
                        args={[undefined, undefined, lamps.length]}
                        frustumCulled={false}
                        onClick={(e) => pick(e, lamps[e.instanceId ?? -1]?.id)}
                    >
                        <boxGeometry />
                        <meshBasicMaterial color="#18202b" />
                    </instancedMesh>
                    <instancedMesh
                        ref={lens}
                        args={[undefined, undefined, lamps.length]}
                        frustumCulled={false}
                    >
                        <boxGeometry />
                        <meshBasicMaterial toneMapped={false} />
                    </instancedMesh>
                </>
            )}
        </>
    )
}
