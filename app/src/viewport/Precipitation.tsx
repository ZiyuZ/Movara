import { useMemo, useSyncExternalStore } from 'react'
import { DoubleSide } from 'three'
import { MeshBasicNodeMaterial } from 'three/webgpu'
import {
    cameraPosition,
    cameraViewMatrix,
    cameraProjectionMatrix,
    uniform,
    vec2,
    vec3,
    vec4,
    uv,
    varying,
    smoothstep,
    hash,
    instanceIndex,
} from 'three/tsl'
import { extend, useFrame } from '@react-three/fiber'
import { useCamera } from '@/store/camera'
import { frameBuffer } from '@/store/frameBuffer'
import { sampleForRender } from './pose'

function kind() {
    const p = frameBuffer.latest()?.snapshot.environment.precipitation
    if (!p || p === 'None') return null
    if ('Rain' in p && p.Rain.intensity > 0) return 'rain'
    if ('Snow' in p && p.Snow.intensity > 0) return 'snow'
    return null
}
export function Precipitation() {
    const active = useSyncExternalStore(frameBuffer.subscribe, kind)
    return active ? <Particles snow={active === 'snow'} /> : null
}

// Deterministic GPU particles in a camera-local wrapping volume. Simulation time also freezes on pause.
const Basic = extend(MeshBasicNodeMaterial)
function particleNodes(snow: boolean) {
    const time = uniform(0),
        wind = uniform(0),
        amount = uniform(0)
    const random = (channel: number) => hash(instanceIndex.mul(8).add(channel))
    const size = vec3(36, 22, 36)
    const velocity = vec3(wind.mul(6), snow ? -1.65 : -16, wind.mul(1.4)).mul(
        random(3).mul(0.53).add(0.74),
    )
    const travel = velocity.mul(time)
    const drift = snow ? time.mul(random(4).add(0.61)).add(random(5).mul(6.28)).sin().mul(0.38) : 0
    const p = vec3(random(0), random(1), random(2))
        .mul(size)
        .add(travel)
        .add(vec3(drift, 0, 0))
    const offset = p.sub(cameraPosition).div(size).add(0.5).fract().sub(0.5).mul(size)
    const eye = cameraViewMatrix.mul(vec4(cameraPosition.add(offset), 1))
    const coord = uv().mul(2).sub(1),
        depth = eye.z.negate()
    const fade = varying(
        smoothstep(0.6, 2, depth)
            .mul(smoothstep(10, 18, offset.length()).oneMinus())
            .mul(random(6).lessThan(amount).select(1, 0)),
    )
    const radius = depth
        .max(0)
        .mul(0.05)
        .add(1)
        .mul(snow ? 0.024 : 0.008)
        .mul(random(7).add(0.55))
    const streak = snow
        ? vec2(0)
        : cameraViewMatrix.mul(vec4(velocity, 0)).xy.mul(coord.y).mul(0.014)
    const vertexNode = cameraProjectionMatrix.mul(
        eye.add(vec4(coord.mul(radius).sub(streak), 0, 0)),
    )
    const opacityNode = smoothstep(0.12, 1, coord.dot(coord))
        .oneMinus()
        .mul(fade)
        .mul(snow ? 0.95 : 0.52)
    return {
        amount,
        wind,
        time,
        nodes: { vertexNode, opacityNode, colorNode: snow ? vec3(1) : vec3(0.68, 0.81, 0.94) },
    }
}
function Particles({ snow }: { snow: boolean }) {
    const uniforms = useMemo(() => particleNodes(snow), [snow])
    useFrame(({ clock }) => {
        if (!useCamera.getState().street) return
        const s = sampleForRender(clock.elapsedTime)
        const env = s?.to.snapshot.environment
        const p = env?.precipitation
        uniforms.amount.value =
            !p || p === 'None'
                ? 0
                : 'Rain' in p
                  ? p.Rain.intensity
                  : 'Snow' in p
                    ? p.Snow.intensity
                    : 0
        uniforms.wind.value = env?.wind_intensity ?? 0
        if (s) uniforms.time.value = s.from.sim_time + (s.to.sim_time - s.from.sim_time) * s.alpha
    })
    return (
        <instancedMesh
            args={[undefined, undefined, 7200]}
            frustumCulled={false}
            raycast={() => {}}
            renderOrder={6}
        >
            <planeGeometry />
            <Basic
                {...uniforms.nodes}
                side={DoubleSide}
                forceSinglePass
                transparent
                depthWrite={false}
                fog={false}
            />
        </instancedMesh>
    )
}
