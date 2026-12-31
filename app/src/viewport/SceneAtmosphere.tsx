import { motorcycle } from '@/store/actorAssets'
import { rearMirror } from './rearMirror'
import { useStreetAudio } from '@/audio/useStreetAudio'
import { rainGround } from './rainGround'
import { notify } from '@/store/notices'
import { Color as DustTint } from 'three'
import i18n from 'i18next'
import { phasePercent, reportPreparation, usePreparation, type WeatherPhase } from '@/store/loading'
import { MapBlend, submitted } from './transition'
import type { Skies } from './streetAssets'
import { useMemo, useRef, useLayoutEffect, useState } from 'react'
import { extend, useThree, useFrame } from '@react-three/fiber'
import { MeshBasicNodeMaterial, type Node, WebGPURenderer } from 'three/webgpu'
import {
    uniform,
    renderGroup,
    positionGeometry,
    vec3,
    mix,
    smoothstep,
    fog,
    positionView,
    positionWorld,
    cameraPosition,
} from 'three/tsl'
import { streetPipeline } from './streetPipeline'
import { enclosure } from './skyVisibility'
import { twilight, type SiteTexture } from './streetscape'
import { streetLight, environmentLight } from './streetLight'
import { hazeSpan, sunlight } from './daylight'
import { useBackend, usePreferences } from '@/store/preferences'
import { fbm } from './terrain'
import { Scene, BackSide, type PerspectiveCamera, Color, MathUtils, Object3D, Vector3 } from 'three'
import { Precipitation } from './Precipitation'
import { plantTime, leafLight, sunlight as leafSun, breeze } from './vegetation'
import { useUI } from '@/store/uiStore'
import { leadingSpray, rainPipeline } from './windshield'
import { observedActor, sampleForRender } from './pose'
import { finishWeatherFrame, sky } from './weather'
import { useCamera } from '@/store/camera'
import type { makeWeather } from './allWeather'

type EnhancedWeather = Awaited<ReturnType<typeof makeWeather>>

function fallback(error: unknown) {
    usePreferences.setState({ enhancedWeather: false })
    notify(
        'warning',
        i18n.t('Enhanced weather unavailable. Using standard weather.'),
        String(error),
    )
}

function solarDirection(target: Vector3, alt = MathUtils.degToRad(sky.sun_elevation_deg ?? 56)) {
    const az = MathUtils.degToRad(sky.sun_azimuth_deg ?? 35)
    return target.set(Math.cos(alt) * Math.cos(az), Math.sin(alt), -Math.cos(alt) * Math.sin(az))
}

// Start the independent cloud field and sky passes alongside the project
// download. The ground level may arrive later with the project model.
export function useStreetSky(camera: PerspectiveCamera, ground: Float32Array, floor: number) {
    const atmosphere = useMemo(skyNodes, [])
    const groundAt = useMemo(() => rainGround(ground, floor), [ground, floor])
    const sample = useRef(groundAt)
    useLayoutEffect(() => { sample.current = groundAt }, [groundAt])
    const renderer = useThree((s) => s.gl)
    const clock = useThree((s) => s.clock)
    const enabled = usePreferences((s) => s.enhancedWeather)
    const native = useBackend((s) => s.name === 'WebGPU')
    const street = useCamera((s) => s.street)
    const [weather, setWeather] = useState<EnhancedWeather>()
    const requested = enabled && native && (street || !!weather?.presented)
    useLayoutEffect(() => {
        if (!requested || !(renderer instanceof WebGPURenderer)) return
        const gpu = renderer
        const controller = new AbortController()
        const { signal } = controller
        let instance: EnhancedWeather | undefined
        function report(phase: WeatherPhase, fraction?: number) {
            if (!signal.aborted)
                usePreparation.setState({ weather: { phase, progress: phasePercent(fraction) } })
        }
        async function load() {
            try {
                report('Loading enhanced weather')
                await new Promise(requestAnimationFrame)
                signal.throwIfAborted()
                const { makeWeather } = await import('./allWeather')
                signal.throwIfAborted()
                instance = await makeWeather(
                    gpu,
                    camera,
                    (x, z) => sample.current(x, z),
                    signal,
                    report,
                    atmosphere.veil,
                    () => [
                        clock.elapsedTime,
                        usePreferences.getState().lighting,
                        solarDirection(atmosphere.solar.value),
                    ],
                )
                if (signal.aborted) instance.dispose()
                else {
                    if (usePreparation.getState().active) usePreparation.setState({ weather: undefined })
                    setWeather(instance)
                }
            } catch (error) {
                if (!signal.aborted) fallback(error)
            }
        }
        void load()
        return () => {
            controller.abort()
            usePreparation.setState({ weather: undefined })
            setWeather(undefined)
            instance?.dispose()
        }
    }, [requested, renderer, camera, clock, atmosphere])
    return { uniforms: atmosphere, weather: requested ? weather : undefined, pending: requested && !weather }
}

const gold = new Color('#ffab5b'),
    white = new Color('#fff6e7'),
    skyFill = new Color('#c9defa'),
    diffuse = new Color('#edf1f5'),
    moon = new Color('#a3bcec'),
    evening = new Color('#ffab70'),
    night = new Color('#202b42'),
    overcast = new Color('#afbfcb')
const clearSky = new Color('#286cc2'),
    horizon = new Color('#d8e7f4')
const Basic = extend(MeshBasicNodeMaterial)
function skyNodes() {
    // Fog belongs to the render pass. Object uniforms on static meshes can stay
    // cached indefinitely after their first draw, even as the weather changes.
    const cover = uniform(0).setGroup(renderGroup),
        solar = uniform(new Vector3()).setGroup(renderGroup),
        sunColor = uniform(new Color()).setGroup(renderGroup),
        zenith = uniform(new Color()).setGroup(renderGroup),
        horizon = uniform(new Color()).setGroup(renderGroup)
    const dir = positionGeometry.div(positionGeometry.length().max(0.0001))
    const d = dir.dot(solar).saturate(),
        h = dir.y.max(0)
    const sky = mix(zenith, horizon, h.mul(-5.35).exp())
    const noise = fbm(dir.xz.mul(2.2).div(h.add(0.06)), true)
    const layer = smoothstep(0.22, 0.57, noise.add(cover.mul(0.79)))
        .mul(smoothstep(0, 0.09, h))
        .mul(smoothstep(0, 0.14, cover))
    const clouds = horizon.mul(cover.mul(-0.43).add(1.23)).add(sunColor.mul(0.15).mul(d))
    const halo = sunColor
        .mul(d.pow(14).mul(0.37).add(d.pow(180).mul(1.3)).add(d.pow(4500).mul(10)))
        .mul(layer.oneMinus())
    const start = uniform(0).setGroup(renderGroup),
        visibility = uniform(2000).setGroup(renderGroup)
    const dense = smoothstep(85, 450, start.add(visibility)).oneMinus()
    // In dense fog use optical distance (2% contrast at the visibility limit).
    // Preserve clear-day aerial perspective over longer sight lines.
    function transmission(distance: Node<'float'>) {
        const depth = distance.sub(start).max(0).div(visibility)
        const loss = mix(depth.mul(3.2).add(0.32), 3.91, dense)
        return depth
            .mul(loss)
            .negate()
            .exp()
            .mul(smoothstep(0.75, 1, depth).oneMinus())
    }
    // For the lightweight sky evaluate the reflection lobe analytically.
    // Changing mist or sun angle never requires baking another environment map.
    function reflection(ray: Node<'vec3'>, rough: Node<'float'>) {
        const blur = rough.mul(rough)
        const y = ray.y.max(0)
        const sky = mix(zenith, horizon, y.mul(-3).exp()).mul(1.65)
        const ground = vec3(0.17, 0.155, 0.122).mul(horizon.r.add(0.08))
        const edge = blur.mul(0.4).add(0.015)
        const lobe = ray.dot(solar).saturate().pow(blur.mul(0.24).add(0.002).reciprocal())
        const direct = sunColor.mul(lobe).mul(cover.oneMinus()).mul(blur.mul(90).add(1).reciprocal()).mul(18)
        return mix(ground, sky.add(direct), smoothstep(edge.negate(), edge, ray.y))
    }
    const ray = positionWorld.sub(cameraPosition)
    const sunward = ray.dot(solar).div(ray.length().max(0.0001)).saturate()
    const scatter = sunColor.mul(sunward.pow(9).mul(0.62).add(0.02)).mul(dense.oneMinus())
    const haze = fog(horizon.rgb.add(scatter), transmission(positionView.length()).oneMinus())
    // At zero contrast even silhouettes against either sky must disappear.
    const veil = (sky: Node<'vec3'>) => mix(sky, horizon.rgb, dense)
    return {
        start,
        visibility,
        haze,
        veil,
        transmission,
        reflection,
        cover,
        solar,
        sunColor,
        zenith,
        horizon,
        colorNode: veil(mix(sky, clouds, layer).add(halo)),
    }
}

const dustTint = new DustTint('#caa67c')
export function SceneAtmosphere({
    hiddenBody,
    center,
    active,
    amount,
    preparing,
    compiled,
    onPresented,
    camera: perspective,
    skies,
    atmosphere,
    floor,
    land,
    probes,
}: {
    hiddenBody: React.RefObject<Object3D | undefined>
    center: Vector3
    preparing: boolean
    compiled: () => void
    onPresented?: () => void
    amount: React.RefObject<number>
    active: boolean
    camera: PerspectiveCamera
    atmosphere: ReturnType<typeof useStreetSky>
    floor: number
    land?: SiteTexture
    skies?: Skies
    probes?: import('./skyVisibility').Visibility
}) {
    const blend = useMemo(() => new MapBlend(), [])
    const blade = useStreetAudio(active, center)
    useLayoutEffect(() => () => blend.dispose(), [blend])
    const quality = usePreferences((s) => s.lighting)
    const { weather, pending, uniforms } = atmosphere
    const sun = useMemo(() => {
        const source = sunlight(quality)
        if (weather) Object.assign(source.light, { colorNode: weather.lightColor })
        return source
    }, [quality, weather])
    useLayoutEffect(() => () => sun.dispose(), [sun])
    const gl = useThree((s) => s.gl)
    const mirror = useRef<ReturnType<typeof rearMirror> | null>(null)
    const rain = useRef<ReturnType<typeof rainPipeline> | null>(null)
    const pipeline = useRef<ReturnType<typeof streetPipeline> | null>(null)
    const fill = useMemo(() => streetLight(probes, land), [probes, land])
    const fillColor = useMemo(() => new Color(), [])
    const reflections = useMemo(
        () => environmentLight(uniforms.reflection, skies, weather),
        [uniforms, skies, weather],
    )
    useLayoutEffect(() => () => fill.dispose(), [fill])
    useLayoutEffect(() => () => reflections.dispose(), [reflections])
    const scene = useThree((s) => s.scene)
    const dome = useRef<Object3D>(null)
    useLayoutEffect(() => {
        if (!(gl instanceof WebGPURenderer)) throw new Error('Missing WebGPU renderer')
        const render =
            quality === 'performance'
                ? null
                : streetPipeline(gl, scene, perspective, quality, uniforms.transmission)
        pipeline.current = render
        return () => {
            pipeline.current = null
            mirror.current?.dispose()
            mirror.current = null
            rain.current?.dispose()
            rain.current = null
            render?.dispose()
        }
    }, [gl, scene, perspective, quality, uniforms])
    useLayoutEffect(() => {
        if (!active) return
        scene.environmentNode = reflections.node
        scene.fogNode = uniforms.haze
        return () => {
            scene.environmentNode = null
            scene.environmentIntensity = 1
            scene.environmentRotation.y = 0
            scene.fogNode = null
        }
    }, [active, scene, reflections, uniforms])
    // Include the selected sky in the first compile. Later weather changes need
    // the same asynchronous pass because they also alter street reflections.
    useLayoutEffect(() => {
        if (pending || !active || !(gl instanceof WebGPURenderer)) return
        if (!preparing && (!weather || weather.compiled)) return
        let cancelled = false
        const frame = requestAnimationFrame(async () => {
            const map = scene.getObjectByName('map')
            const visible = map?.visible ?? false
            const target = gl.getRenderTarget(),
                mrt = gl.getMRT()
            try {
                if (map) map.visible = false
                pipeline.current?.bindForCompile()
                const report = (fraction?: number) => {
                    if (cancelled) return
                    if (preparing || !weather) return reportPreparation('Compiling 3D scene', fraction)
                    const progress = phasePercent(fraction)
                    const phase = 'Compiling weather shaders'
                    const previous = usePreparation.getState().weather
                    if (previous?.phase !== phase || previous.progress !== progress)
                        usePreparation.setState({ weather: { phase, progress } })
                }
                report()
                const work = gl.compileAsync(scene, perspective, null, (event) => {
                    if (event.total) report(event.loaded / event.total)
                })
                // Restore the interactive map as soon as Three captures the pass state.
                gl.setRenderTarget(target)
                gl.setMRT(mrt)
                if (map) map.visible = visible
                await work
                if (!cancelled && weather) {
                    weather.compiled = true
                    usePreparation.setState({
                        weather: { phase: 'Rendering first frame' },
                    })
                }
            } catch (error) {
                if (!cancelled && weather) {
                    fallback(error)
                    return
                }
                const recover = useBackend.getState().recover
                if (!cancelled && recover) recover()
                else if (!cancelled)
                    notify('error', i18n.t('Scene compilation failed'), String(error))
            } finally {
                if (!cancelled) {
                    gl.setRenderTarget(target)
                    gl.setMRT(mrt)
                    if (map) map.visible = visible
                    if (preparing && (!weather || weather.compiled)) compiled()
                }
            }
        })
        return () => {
            cancelled = true
            cancelAnimationFrame(frame)
        }
    }, [preparing, pending, weather, active, compiled, gl, perspective, scene, quality])
    const target = sun.light.target
    const forward = useMemo(() => new Vector3(), [])
    const adapted = useRef(false)
    useFrame(({ camera, clock }, delta) => {
        if (!active) return
        const light = sun.light
        const env = sky
        const alt = MathUtils.degToRad(env?.sun_elevation_deg ?? 56)
        const cloud = env?.cloud_cover ?? 0.15
        uniforms.cover.value = cloud
        const day = MathUtils.smoothstep(alt, -0.17, 0.2)
        const warmth = 1 - MathUtils.smoothstep(alt, 0.025, 0.66)
        const noon = Math.max(0, Math.sin(alt))
        const overhead = -camera.getWorldDirection(forward).y
        const range = overhead > 0.25 ? Math.max(0, camera.position.y / overhead) : 0
        target.position.copy(camera.position).addScaledVector(forward, range || 26)
        target.position.y = 0
        solarDirection(uniforms.solar.value, alt)
        light.position.copy(uniforms.solar.value).multiplyScalar(210).add(target.position)
        light.color.copy(white).lerp(gold, warmth)
        light.intensity =
            alt <= 0
                ? 0
                : (1.48 + 2.88 * noon) * (1 - cloud * 0.9) * MathUtils.smoothstep(alt, 0, 0.08)
        const sample = sampleForRender()
        plantTime.value = sample?.time ?? clock.elapsedTime
        breeze.value = sky.wind_intensity
        leafSun.value.copy(uniforms.solar.value)
        leafLight.value = (0.12 + 0.88 * noon) * (1 - cloud * 0.76) * day
        if (weather?.compiled && !weather.presenting && camera === perspective && !preparing) {
            try {
                weather.update(
                    clock.elapsedTime,
                    quality,
                    uniforms.solar.value,
                    light.color,
                    light.intensity,
                )
            } catch (error) {
                fallback(error)
            }
        }
        sun.update(perspective, cloud)
        fillColor
            .copy(moon)
            .lerp(skyFill, day)
            .lerp(evening, day * warmth * 0.26)
            .lerp(diffuse, cloud * day)
        const ambient = 0.26 + day * (0.36 + noon * 0.42 + cloud * 1.05)
        const windows = usePreferences.getState().windows
        const darkness = twilight(sky.sun_elevation_deg)
        fill.update(
            fillColor,
            ambient,
            uniforms.solar.value,
            light.color,
            light.intensity,
            sky.road_wetness,
            darkness,
            windows === 'auto' ? darkness : Number(windows === 'on'),
        )
        scene.environmentIntensity = (skies ? 0.055 : 0.18) + day * (0.16 + noon * 0.12)
        reflections.update(alt, cloud, scene.environmentIntensity)
        scene.environmentRotation.y = MathUtils.degToRad(env.sun_azimuth_deg ?? 35)
        uniforms.start.value = env?.fog_start_m ?? 0
        uniforms.visibility.value = hazeSpan(
            env?.fog_visibility_m ?? 2000,
            uniforms.start.value,
            camera.position.y - floor,
            overhead,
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
        if (pipeline.current) {
            // Meter sky access and glare, bounded so weather and signals
            // remain legible. Adapt to darkness slower than to brightness.
            const shade = enclosure(probes, camera.position, forward)
            const glare = Math.max(0, forward.dot(uniforms.solar.value)) ** 9 * day * (1 - cloud)
            const desired =
                (1.06 + (1 - noon) * 0.55 + cloud * day * 0.12) * (1 + shade * day * 0.38 - glare * 0.16)
            const ev = pipeline.current.exposure
            ev.value = adapted.current
                ? Math.exp(MathUtils.damp(Math.log(ev.value), Math.log(desired), desired > ev.value ? 1.8 : 4.2, Math.min(delta, 0.1)))
                : desired
            adapted.current = true
        }
        dome.current?.position.copy(camera.position)
    })
    const priming = useRef(false)
    // Keep the map on its direct path, without film grading or extra render targets.
    useFrame(({ camera }, dt) => {
        blade.current = undefined
        // Keep the last frame on screen while the offscreen passes own the renderer.
        // Do not fill the GPU queue with copies of a costly first frame.
        if (
            (active && priming.current) ||
            pending ||
            (weather && (!weather.compiled || weather.presenting))
        )
            return
        // An asynchronous street compile can yield on another frame or even
        // outlive a session change. Its output binding is the street G-buffer.
        // Begin this canvas frame on the screen so the 2D pass and compositor
        // never inherit the previous scene's multiple render targets.
        if (gl instanceof WebGPURenderer) {
            gl.setRenderTarget(null)
            gl.setMRT(null)
        }
        if (preparing) {
            const map = scene.getObjectByName('map')
            if (map instanceof Scene) gl.render(map, camera)
            return
        }
        const integrated = pipeline.current?.glass
        if (integrated) integrated.enabled.value = 0
        let throughGlass = false
        const controls = useCamera.getState()
        if (
            active &&
            camera === perspective &&
            controls.view === 'hood' &&
            usePreparation.getState().effect?.stage !== 'requested' &&
            gl instanceof WebGPURenderer
        ) {
            const sample = sampleForRender()
            const vehicle = sample && observedActor(sample.to, useUI.getState().entityId)
            if (sample && vehicle && vehicle.kind !== 'Pedestrian' && vehicle.kind !== 'Cyclist' && !motorcycle(vehicle.vehicle_body)) {
                const spray = leadingSpray(sample.to, vehicle)
                if (
                    integrated || rain.current ||
                    sky.rain + spray > 0.005 ||
                    controls.wiper === 'Slow wipe' ||
                    controls.wiper === 'Fast wipe'
                ) {
                    if (!integrated && !rain.current)
                        rain.current = rainPipeline(gl, scene, perspective, pipeline.current?.image)
                    const glass = integrated ?? rain.current!.glass
                    throughGlass = glass.update(
                        sample.to.session_id + '/' + sample.to.run_id + '/' + vehicle.id,
                        plantTime.value,
                        Math.abs(vehicle.speed),
                        perspective.aspect,
                        spray,
                    )
                    if (throughGlass) blade.current = glass.blade
                }
            }
        }
        if (throughGlass && rain.current) rain.current.render()
        else if (active && camera === perspective && pipeline.current) pipeline.current.render()
        else gl.render(scene, camera)
        if (active && gl instanceof WebGPURenderer) blend.draw(gl, scene, camera, amount.current)
        if (!active || camera !== perspective || !(gl instanceof WebGPURenderer)) {
            mirror.current?.hide()
            return
        }
        const showMirrors =
            useUI.getState().mode === 'drive' &&
            usePreferences.getState().rearMirror &&
            controls.view === 'hood' &&
            amount.current >= 1
        if (showMirrors) mirror.current ??= rearMirror(pipeline.current)
        mirror.current?.draw(gl, scene, center, sun, showMirrors, dt, hiddenBody.current)
        finishWeatherFrame(gl)
        const skyFrame = weather && !weather.presented ? weather : undefined
        if (!onPresented && !skyFrame) return
        priming.current = true
        const ready = skyFrame ? skyFrame.present() : submitted(gl)
        void ready.then(
            () => {
                priming.current = false
                if (skyFrame?.signal.aborted) return
                if (skyFrame) usePreparation.setState({ weather: undefined })
                onPresented?.()
            },
            (error) => {
                priming.current = false
                if (skyFrame && !skyFrame.signal.aborted) fallback(error)
                else useBackend.getState().recover?.()
            },
        )
    }, 1)
    return (
        <>
            <group visible={active}>
                {weather ? <primitive object={weather.layer} /> : <Precipitation />}
                <mesh visible={!weather} ref={dome} renderOrder={-2}>
                    <sphereGeometry args={[8000, 32, 16]} />
                    <Basic
                        colorNode={uniforms.colorNode}
                        side={BackSide}
                        depthWrite={false}
                        fog={false}
                    />
                </mesh>
                <primitive object={fill.light} />
                <primitive object={target} />
                <primitive object={sun.light} />
            </group>
        </>
    )
}
