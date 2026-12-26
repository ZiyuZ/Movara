import { createWeather, createWeatherSky, createPrecipitation } from 'allweatherjs'
import { createCloudShadow } from 'allweatherjs/shadow-gpu'
import { Color, MathUtils, Scene, type PerspectiveCamera, type Vector3 } from 'three'
import { type Node, NodeMaterial, type WebGPURenderer } from 'three/webgpu'
import { float, uniform, texture, cameraViewMatrix, vec4, smoothstep } from 'three/tsl'
import type { LightingQuality } from '@/store/preferences'
import { useCamera } from '@/store/camera'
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

export async function makeWeather(
    renderer: WebGPURenderer,
    camera: PerspectiveCamera,
    groundAt: (x: number, z: number) => number,
) {
    // Keep the asynchronous construction detached from the live scene.
    const layer = new Scene()
    const clouds = await createWeatherSky({ scene: layer, renderer, camera })
    // The street pipeline also writes normals and roughness. Route sky colour
    // through Three's normal output path so it fills every bound target.
    const material = clouds.sky.material
    if (!(material instanceof NodeMaterial) || !material.fragmentNode) {
        clouds.dispose()
        throw new Error('Missing native sky material')
    }
    material.fog = false
    material.outputNode = material.fragmentNode
    material.fragmentNode = null
    let weather: ReturnType<typeof climate> | undefined
    let particles: ReturnType<typeof createPrecipitation> | undefined
    let previous: number | undefined
    let run: string | undefined
    let view = useCamera.getState().view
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
        const sample = sampleForRender(elapsed)
        const time = sample
            ? MathUtils.lerp(sample.from.sim_time, sample.to.sim_time, sample.alpha)
            : elapsed
        const id = sample?.to.run_id
        const nextView = useCamera.getState().view
        const dt = time - (previous ?? time)
        const seek = previous === undefined || run !== id || dt < 0 || dt > 0.5
        if (seek || view !== nextView || level !== levels[quality]) {
            clouds.invalidateHistory()
            particles?.dispose()
            particles = undefined
        }
        if (seek || !weather) weather = climate()
        level = levels[quality]
        view = nextView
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
        if (precipitationMask()) {
            particles ??= createPrecipitation({ scene: layer, quality: level, seed, groundAt })
            particles.update(camera, state, seek ? 0 : dt)
        } else if (particles) {
            particles.dispose()
            particles = undefined
        }
    }
    return {
        layer,
        lightColor,
        reflection,
        update,
        dispose() {
            particles?.dispose()
            clouds.dispose()
        },
    }
}
