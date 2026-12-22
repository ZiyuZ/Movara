import { notify } from '@/store/notices'
import { Color as DustTint } from 'three'
import i18n from 'i18next'
import { usePreparation } from '@/store/loading'
import { MapBlend } from './transition'
import type { Skies } from './streetAssets'
import { useMemo, useRef, useLayoutEffect } from 'react'
import { extend, useThree, useFrame } from '@react-three/fiber'
import { MeshBasicNodeMaterial, WebGPURenderer } from 'three/webgpu'
import {
    uniform,
    positionGeometry,
    mix,
    smoothstep,
    fog,
    positionView,
    positionWorld,
    cameraPosition,
} from 'three/tsl'
import { streetPipeline } from './streetPipeline'
import { skyProbe, sunlight } from './daylight'
import { useBackend, usePreferences } from '@/store/preferences'
import { fbm } from './terrain'
import {
    Scene,
    BackSide,
    type PerspectiveCamera,
    Color,
    HemisphereLight,
    MathUtils,
    Object3D,
    Vector3,
} from 'three'
import { Precipitation } from './Precipitation'
import { sky } from './weather'

const gold = new Color('#ffab5b'),
    white = new Color('#fff9ed'),
    moon = new Color('#a3bcec'),
    evening = new Color('#ffab70'),
    night = new Color('#202b42'),
    overcast = new Color('#afbfcb')
const clearSky = new Color('#286cc2'),
    horizon = new Color('#d8e7f4')
const Basic = extend(MeshBasicNodeMaterial)
function skyNodes() {
    const cover = uniform(0),
        solar = uniform(new Vector3()),
        sunColor = uniform(new Color()),
        zenith = uniform(new Color()),
        horizon = uniform(new Color())
    const dir = positionGeometry.div(positionGeometry.length().max(0.0001))
    const d = dir.dot(solar).saturate(),
        h = dir.y.max(0)
    const sky = mix(zenith, horizon, h.mul(-5.35).exp())
    const noise = fbm(dir.xz.mul(2.2).div(h.add(0.06)))
    const layer = smoothstep(0.22, 0.57, noise.add(cover.mul(0.79)))
        .mul(smoothstep(0, 0.09, h))
        .mul(smoothstep(0, 0.14, cover))
    const clouds = horizon.mul(cover.mul(-0.43).add(1.23)).add(sunColor.mul(0.15).mul(d))
    const halo = sunColor
        .mul(d.pow(14).mul(0.37).add(d.pow(180).mul(1.3)).add(d.pow(4500).mul(10)))
        .mul(layer.oneMinus())
    const start = uniform(0),
        visibility = uniform(2000)
    const depth = positionView.length().sub(start).max(0).div(visibility)
    const density = positionWorld.y.max(0).mul(-0.018).exp().mul(0.35).add(0.65)
    const extinction = depth.mul(density).mul(-0.32).sub(depth.mul(depth).mul(3.2)).exp().oneMinus()
    const ray = positionWorld.sub(cameraPosition)
    const sunward = ray.dot(solar).div(ray.length().max(0.0001)).saturate()
    const scatter = sunColor.mul(sunward.pow(9).mul(0.62).add(0.02))
    const haze = fog(horizon.rgb.add(scatter), extinction.max(smoothstep(0.75, 1, depth)))
    return {
        start,
        visibility,
        haze,
        cover,
        solar,
        sunColor,
        zenith,
        horizon,
        colorNode: mix(sky, clouds, layer).add(halo),
    }
}

const dustTint = new DustTint('#caa67c')
export function SceneAtmosphere({
    active,
    amount,
    preparing,
    compiled,
    camera: perspective,
    skies,
}: {
    preparing: boolean
    compiled: () => void
    amount: React.RefObject<number>
    active: boolean
    camera: PerspectiveCamera
    skies?: Skies
}) {
    const blend = useMemo(() => new MapBlend(), [])
    useLayoutEffect(() => () => blend.dispose(), [blend])
    const environment = useMemo(skyProbe, [])
    useLayoutEffect(() => () => environment.map.dispose(), [environment])
    const quality = usePreferences((s) => s.lighting)
    const sun = useMemo(() => sunlight(quality), [quality])
    useLayoutEffect(() => () => sun.dispose(), [sun])
    const gl = useThree((s) => s.gl)
    const pipeline = useRef<ReturnType<typeof streetPipeline> | null>(null)
    const hemisphere = useRef<HemisphereLight>(null)
    const scene = useThree((s) => s.scene)
    const dome = useRef<Object3D>(null)
    const uniforms = useMemo(skyNodes, [])
    useLayoutEffect(() => {
        if (!(gl instanceof WebGPURenderer)) throw new Error('Missing WebGPU renderer')
        if (quality === 'performance') return
        const render = streetPipeline(gl, scene, perspective, quality)
        pipeline.current = render
        return () => {
            pipeline.current = null
            render.dispose()
        }
    }, [gl, scene, perspective, quality])
    useLayoutEffect(() => {
        if (!active) return
        scene.environment = environment.map
        scene.fogNode = uniforms.haze
        return () => {
            scene.environment = null
            scene.environmentIntensity = 1
            scene.environmentRotation.y = 0
            scene.fogNode = null
        }
    }, [active, scene, environment, uniforms])
    // Precompile with the actual fog, lighting and MRT layout. While the compiler
    // yields, keep the live map on the canvas, outside the street render pass.
    useLayoutEffect(() => {
        if (!preparing || !(gl instanceof WebGPURenderer)) return
        let cancelled = false
        const frame = requestAnimationFrame(async () => {
            const map = scene.getObjectByName('map')
            const target = gl.getRenderTarget(),
                mrt = gl.getMRT()
            try {
                if (map) map.visible = false
                const work =
                    pipeline.current?.prepare() ??
                    gl.compileAsync(scene, perspective, null, (event) => {
                        if (!cancelled && event.total)
                            usePreparation.setState({
                                progress: 85 + Math.round((14 * event.loaded) / event.total),
                            })
                    })
                // PassNode leaves its target bound across await. Restore it for
                // the interactive map as soon as Three captures the pass state.
                gl.setRenderTarget(target)
                gl.setMRT(mrt)
                if (map) map.visible = true
                await work
            } catch (error) {
                const recover = useBackend.getState().recover
                if (!cancelled && recover) recover()
                else if (!cancelled)
                    notify('error', i18n.t('Scene compilation failed'), String(error))
            } finally {
                if (!cancelled) {
                    gl.setRenderTarget(target)
                    gl.setMRT(mrt)
                    if (map) map.visible = true
                    compiled()
                }
            }
        })
        return () => {
            cancelled = true
            cancelAnimationFrame(frame)
        }
    }, [preparing, compiled, gl, perspective, scene, quality])
    const target = sun.light.target
    const forward = useMemo(() => new Vector3(), [])
    useFrame(({ camera }) => {
        if (!active) return
        const light = sun.light,
            fill = hemisphere.current
        if (!fill) return
        const env = sky
        const alt = MathUtils.degToRad(env?.sun_elevation_deg ?? 56)
        const az = MathUtils.degToRad(env?.sun_azimuth_deg ?? 35)
        const cloud = env?.cloud_cover ?? 0.15
        uniforms.cover.value = cloud
        const day = MathUtils.smoothstep(alt, -0.17, 0.2)
        const warmth = 1 - MathUtils.smoothstep(alt, 0.025, 0.66)
        const noon = Math.max(0, Math.sin(alt))
        const overhead = -camera.getWorldDirection(forward).y
        const range = overhead > 0.25 ? Math.max(0, camera.position.y / overhead) : 0
        target.position.copy(camera.position).addScaledVector(forward, range || 26)
        target.position.y = 0
        uniforms.solar.value.set(
            Math.cos(alt) * Math.cos(az),
            Math.sin(alt),
            -Math.cos(alt) * Math.sin(az),
        )
        light.position.copy(uniforms.solar.value).multiplyScalar(210).add(target.position)
        light.color.copy(white).lerp(gold, warmth)
        light.intensity =
            alt <= 0
                ? 0
                : (1.48 + 2.88 * noon) * (1 - cloud * 0.9) * MathUtils.smoothstep(alt, 0, 0.08)
        sun.update(perspective, cloud)
        fill.color
            .copy(moon)
            .lerp(horizon, day)
            .lerp(evening, day * warmth * 0.35)
        fill.intensity = 0.36 + day * (0.08 + noon * 0.23 + cloud * 1.18)
        scene.environment = skies ? (alt < 0.19 ? skies.dusk : skies.day) : environment.map
        scene.environmentIntensity = (skies ? 0.055 : 0.18) + day * (0.16 + noon * 0.12)
        scene.environmentRotation.y = az
        uniforms.start.value = env?.fog_start_m ?? 0
        uniforms.visibility.value = Math.max(
            1,
            (env?.fog_visibility_m ?? 2000) - uniforms.start.value,
        )
        uniforms.horizon.value
            .copy(horizon)
            .lerp(evening, warmth)
            .lerp(overcast, cloud)
            .lerp(dustTint, sky.dust * 0.82)
            .lerp(night, 1 - day)
        uniforms.zenith.value
            .copy(clearSky)
            .lerp(overcast, cloud)
            .lerp(dustTint, sky.dust * 0.82)
            .lerp(night, 1 - day)
            .multiplyScalar(0.38 + day * 0.62)
        uniforms.sunColor.value.copy(light.color).multiplyScalar(day * (1 - cloud) * 0.8)
        if (!skies)
            environment.update(
                alt,
                cloud,
                uniforms.horizon.value,
                uniforms.zenith.value,
                light.color,
            )
        if (pipeline.current)
            pipeline.current.exposure.value = 1.06 + (1 - noon) * 0.45 + cloud * 0.17
        dome.current?.position.copy(camera.position)
    })
    // Keep the map on its direct path, without film grading or extra render targets.
    useFrame(({ camera }) => {
        if (preparing) {
            const map = scene.getObjectByName('map')
            if (map instanceof Scene) gl.render(map, camera)
            return
        }
        if (active && camera === perspective && pipeline.current) pipeline.current.render()
        else gl.render(scene, camera)
        if (active && gl instanceof WebGPURenderer) blend.draw(gl, scene, camera, amount.current)
    }, 1)
    return (
        <>
            <group visible={active}>
                <Precipitation />
                <mesh ref={dome} renderOrder={-2}>
                    <sphereGeometry args={[8000, 32, 16]} />
                    <Basic
                        colorNode={uniforms.colorNode}
                        side={BackSide}
                        depthWrite={false}
                        fog={false}
                    />
                </mesh>
                <hemisphereLight ref={hemisphere} args={['#e4f3ff', '#a7ac96', 2]} />
                <primitive object={target} />
                <primitive object={sun.light} />
            </group>
        </>
    )
}
