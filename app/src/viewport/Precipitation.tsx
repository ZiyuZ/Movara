import { usePreparation } from '@/store/loading'
import { useMemo, useRef } from 'react'
import { DoubleSide, type InstancedMesh } from 'three'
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
import { sky, lowBeamsOn } from './weather'
import { useUI } from '@/store/uiStore'
import { observedActor, sampleForRender } from './pose'

export function Precipitation() {
    return (
        <>
            <Particles snow={false} />
            <Particles snow />
        </>
    )
}

// Deterministic GPU particles in a camera-local wrapping volume. Simulation time also freezes on pause.
const Basic = extend(MeshBasicNodeMaterial)
function particleNodes(snow: boolean) {
    const time = uniform(0),
        speed = uniform(0),
        day = uniform(1),
        beam = uniform(0),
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
    // Project the drop's relative velocity. Driving into rain produces
    // outward streaks at the edges of the view, even without crosswind.
    const v = cameraViewMatrix.mul(vec4(velocity, 0))
    const apparent = v.xy.add(eye.xy.mul(v.z.add(speed)).div(depth.max(1)))
    const axis = apparent.div(apparent.length().max(0.01))
    const width = vec2(axis.y.negate(), axis.x).mul(coord.x).mul(radius)
    const travelOnScreen = apparent.mul(random(4).mul(0.004).add(0.004)).mul(coord.y)
    const shape = snow ? coord.mul(radius) : width.add(travelOnScreen)
    const vertexNode = cameraProjectionMatrix.mul(eye.add(vec4(shape, 0, 0)))
    const inBeam = smoothstep(0.16, 0.64, eye.x.abs().div(depth.max(1)))
        .oneMinus()
        .mul(smoothstep(0.21, 1, eye.y.negate()))
        .mul(beam)
    const radiance = varying(day.mul(0.77).add(0.105).add(inBeam.mul(0.68)))
    const opacityNode = smoothstep(0.12, 1, coord.dot(coord))
        .oneMinus()
        .mul(fade)
        .mul(snow ? 0.95 : 0.36)
    return {
        amount,
        day,
        speed,
        beam,
        wind,
        time,
        nodes: {
            vertexNode,
            opacityNode,
            colorNode: (snow ? vec3(1) : vec3(0.68, 0.81, 0.94)).mul(radiance),
        },
    }
}
function Particles({ snow }: { snow: boolean }) {
    const mesh = useRef<InstancedMesh>(null)
    const uniforms = useMemo(() => particleNodes(snow), [snow])
    useFrame(() => {
        if (!mesh.current) return
        const wet = (snow ? sky.snow : sky.rain) > 0.001
        mesh.current.visible = wet || usePreparation.getState().active
        mesh.current.count = wet ? 7200 : 0
        if (!wet || !useCamera.getState().street) return
        const s = sampleForRender()
        const view = useCamera.getState().view
        const actor =
            s && (view === 'hood' || view === 'chase')
                ? observedActor(s.to, useUI.getState().entityId)
                : undefined
        uniforms.speed.value = actor?.speed ?? 0
        uniforms.day.value = Math.max(0, Math.min(1, (sky.sun_elevation_deg + 5) / 30))
        uniforms.beam.value = Number(
            view === 'hood' &&
                !!actor &&
                actor.kind !== 'Pedestrian' &&
                actor.kind !== 'Cyclist' &&
                lowBeamsOn(),
        )
        uniforms.amount.value = snow ? sky.snow : sky.rain
        uniforms.wind.value = sky.wind_intensity
        if (s) uniforms.time.value = s.time
    })
    return (
        <instancedMesh
            ref={mesh}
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
