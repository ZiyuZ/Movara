import { submitted } from './transition'
import { createWeather, createWeatherSky, createPrecipitation, prepareSky } from 'allweatherjs'
import { createCloudShadow } from 'allweatherjs/shadow-gpu'
import { Color, MathUtils, Scene, type PerspectiveCamera, type Vector3 } from 'three'
import { type Node, NodeMaterial, type WebGPURenderer } from 'three/webgpu'
import { float, uniform, texture, cameraViewMatrix, vec4, smoothstep } from 'three/tsl'
import type { WeatherPhase } from '@/store/loading'
import type { LightingQuality } from '@/store/preferences'
import { sampleForRender } from './pose'
import { windBearing } from './vegetation'
import { sky, precipitationMask } from './weather'

const levels = { performance: 'low', balanced: 'medium', high: 'medium', ultra: 'high' } as const
const seed = 231

// At the equator on the equinox, solar elevation is linear in solar time.
// This gives the library the correct atmospheric colours for Movara's sun.
const climate = () =>
    createWeather({
        latitude: 0,
        day: 81,
        timeScale: 0,
        transition: 0,
        flashes: false,
        direction: windBearing,
        cloudscape: { cirrus: 0.42, ripples: 0.32, development: 0.56, spacing: 440 },
        seed,
    })

// AllWeather creates its private shadow, ray-march and resolve passes on the
// first update. Collect just that submission without changing the live renderer.
// Each pass must compile with its own target and finish before its consumer.
function skyPasses(renderer: WebGPURenderer) {
    type Pass = Parameters<WebGPURenderer['render']>
    const passes: { args: Pass; target: ReturnType<WebGPURenderer['getRenderTarget']> }[] = []
    let collecting = true
    const methods = new Map<PropertyKey, unknown>()
    const capture = (...args: Pass) => passes.push({ args, target: renderer.getRenderTarget() })
    const skyRenderer = new Proxy(renderer, {
        get(target, key) {
            if (collecting && key === 'render') return capture
            if (methods.has(key)) return methods.get(key)
            const value = Reflect.get(target, key)
            if (typeof value !== 'function') return value
            const bound = value.bind(target)
            methods.set(key, bound)
            return bound
        },
    })
    return {
        skyRenderer,
        async prepare(signal: AbortSignal, progress: (fraction: number) => void) {
            collecting = false
            // The map can still render between submissions. Never leave a
            // private sky target bound across an await.
            function onTarget<T>(target: ReturnType<WebGPURenderer['getRenderTarget']>, run: () => T) {
                const previous = renderer.getRenderTarget()
                const mrt = renderer.getMRT()
                const depth = renderer.depth
                try {
                    renderer.setMRT(null)
                    renderer.depth = target?.depthBuffer ?? depth
                    renderer.setRenderTarget(target)
                    return run()
                } finally {
                    renderer.depth = depth
                    renderer.setRenderTarget(previous)
                    renderer.setMRT(mrt)
                }
            }
            try {
                for (const [i, { args, target }] of passes.entries()) {
                    signal.throwIfAborted()
                    // compileAsync uses renderer.depth, render uses the target's depth.
                    // Match them to avoid compiling a second pipeline on the first draw.
                    await onTarget(target, () => renderer.compileAsync(...args))
                    signal.throwIfAborted()
                    onTarget(target, () => renderer.render(...args))
                    await submitted(renderer)
                    progress((i + 1) / passes.length)
                }
            } finally {
                passes.length = 0
            }
        },
    }
}

export async function makeWeather(
    renderer: WebGPURenderer,
    camera: PerspectiveCamera,
    groundAt: (x: number, z: number) => number,
    signal: AbortSignal,
    report: (phase: WeatherPhase, fraction?: number) => void,
    veil: (sky: Node<'vec3'>) => Node<'vec3'>,
    initial: () => [number, LightingQuality, Vector3],
) {
    // Keep the asynchronous construction detached from the live scene.
    const layer = new Scene()
    report('Preparing clouds')
    const fields = await prepareSky()
    signal.throwIfAborted()
    const { skyRenderer, prepare } = skyPasses(renderer)
    report('Preparing sky lighting')
    await new Promise(requestAnimationFrame)
    signal.throwIfAborted()
    const clouds = await createWeatherSky({ scene: layer, renderer: skyRenderer, camera, fields })
    // The street pipeline also writes normals and roughness. Route sky colour
    // through Three's normal output path so it fills every bound target.
    const material = clouds.sky.material
    if (!(material instanceof NodeMaterial) || !material.fragmentNode) {
        clouds.dispose()
        throw new Error('Missing native sky material')
    }
    material.fog = false
    // The external WGSL sky returns RGBA, while NodeMaterial erases its output type.
    const skyColor = material.fragmentNode as Node<'vec4'>
    material.outputNode = vec4(veil(skyColor.rgb), skyColor.a)
    material.fragmentNode = null
    let weather: ReturnType<typeof climate> | undefined
    let particles: ReturnType<typeof createPrecipitation> | undefined
    let previous: number | undefined
    let run: string | undefined
    let level: (typeof levels)[LightingQuality] | undefined
    const image = texture(clouds.reflection.skyTexture.value)
    const toSky = uniform(clouds.reflection.toSky.value)
    function reflection(ray: Node<'vec3'>) {
        // AllWeather renders its target with inverted raster Y on WebGPU.
        const q = toSky.mul(cameraViewMatrix.mul(vec4(ray, 0)).xyz)
        const p = q.xy.div(q.z.max(0.0001))
        const edge = p.min(p.oneMinus())
        return {
            color: image.sample(p.saturate()).level(float(0)).rgb,
            weight: smoothstep(0.002, 0.095, edge.x.min(edge.y))
                .mul(smoothstep(0.04, 0.32, ray.y))
                .mul(smoothstep(0, 0.08, q.z)),
        }
    }
    const direct = uniform(new Color())
    const lightColor = direct.mul(createCloudShadow(clouds.shadowUniforms)().mul(0.72).oneMinus())

    function update(
        elapsed: number,
        quality: LightingQuality,
        solar: Vector3,
        color: Color,
        intensity: number,
    ) {
        const sample = sampleForRender()
        const time = sample?.time ?? elapsed
        const id = sample?.to.run_id
        const dt = time - (previous ?? time)
        const seek = previous === undefined || run !== id || dt < 0 || dt > 0.5
        if (seek || level !== levels[quality]) clouds.invalidateHistory()
        // Camera moves and dry spells shouldn't tear down GPU particle buffers.
        if (level !== levels[quality]) {
            particles?.dispose()
            particles = createPrecipitation({ scene: layer, quality: levels[quality], seed, groundAt })
        }
        if (seek || !weather) weather = climate()
        level = levels[quality]
        previous = time
        run = id
        weather.set({
            clouds: sky.cloud_cover,
            fog: Math.max(sky.dust, 1 - MathUtils.smoothstep(sky.fog_visibility_m, 20, 950)),
            speed: sky.wind_intensity * 14,
            rain: sky.rain,
            snow: sky.snow,
        })
        weather.setHour(6 + sky.sun_elevation_deg / 15)
        const state = weather.update(seek ? time % 86400 : dt)
        Object.assign(state.sun, solar)
        state.moon.x = -solar.x
        state.moon.y = -solar.y
        state.moon.z = -solar.z
        state.wetness = sky.road_wetness
        state.season = sky.snow > 0 ? 3 : 0
        direct.value.copy(color).multiplyScalar(intensity)
        clouds.update(state, level)
        image.value = clouds.reflection.skyTexture.value
        if (particles) {
            particles.group.visible = precipitationMask() !== 0
            if (particles.group.visible) particles.update(camera, state, seek ? 0 : dt)
        }
    }
    const instance = {
        compiled: false,
        presenting: false,
        presented: false,
        signal,
        async present() {
            instance.presenting = true
            await submitted(renderer)
            instance.presenting = false
            instance.presented = true
        },
        layer,
        lightColor,
        reflection,
        update,
        dispose() {
            particles?.dispose()
            clouds.dispose()
        },
    }
    try {
        await new Promise(requestAnimationFrame)
        signal.throwIfAborted()
        update(...initial(), new Color(), 0)
        // Empty draws participate in the initial async scene compile only.
        if (particles) {
            particles.group.visible = true
            for (const mesh of particles.group.children) mesh.visible = true
            groundAt(camera.position.x, camera.position.z)
        }
        await prepare(signal, (fraction) => report('Preparing sky lighting', fraction))
        return instance
    } catch (error) {
        instance.dispose()
        throw error
    }
}
