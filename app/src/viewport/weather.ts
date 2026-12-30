import { reduceMotion } from '@/lib/reveal'
import { useEffect, useRef } from 'react'
import { useCamera } from '@/store/camera'
import { usePreparation, type EffectPhase } from '@/store/loading'
import { submitted } from './transition'
import { useFrame } from '@react-three/fiber'
import { MathUtils, Mesh, MeshStandardMaterial, type Texture, type Group } from 'three'
import { MeshStandardNodeMaterial, type WebGPURenderer } from 'three/webgpu'
import {
    materialColor,
    mix,
    mx_noise_float,
    positionWorld,
    uniform,
    vec3,
    vec4,
    texture,
} from 'three/tsl'
import { frameBuffer } from '@/store/frameBuffer'
import { useUI } from '@/store/uiStore'
import type { EnvironmentState } from '@/generated'

// One visual clock for sky, roads, lights and particles. Never change the recorded frame.
const keys = [
    'sun_elevation_deg',
    'sun_azimuth_deg',
    'fog_visibility_m',
    'fog_start_m',
    'cloud_cover',
    'wind_intensity',
    'road_wetness',
    'puddle_cover',
    'snow_cover',
    'sand_cover',
] as const
type Sky = Pick<EnvironmentState, (typeof keys)[number]> & {
    rain: number
    snow: number
    dust: number
}
export const sky: Sky = {
    sun_elevation_deg: 56,
    sun_azimuth_deg: 35,
    fog_visibility_m: 2000,
    fog_start_m: 0,
    cloud_cover: 0.15,
    wind_intensity: 0,
    road_wetness: 0,
    puddle_cover: 0,
    snow_cover: 0,
    sand_cover: 0,
    rain: 0,
    snow: 0,
    dust: 0,
}
let beams = false
export function lowBeamsOn() {
    return beams
}
function needsLights(sun: number, visibility: number, rain: number) {
    return sun < 10 || visibility < 180 || rain >= 0.5
}
const defaults = { ...sky }
export const snowCover = uniform(0),
    sandCover = uniform(0)
let run: string | undefined
export function precipitationMask() {
    return Number(sky.rain > 0.001) + 2 * Number(sky.snow > 0.001)
}

function effectFor(env: EnvironmentState | undefined): EffectPhase | undefined {
    const p = env?.precipitation
    if (p && p !== 'None') {
        if ('Rain' in p && p.Rain.intensity > 0)
            return useCamera.getState().view === 'hood' ? 'Preparing windshield' : 'Preparing rain'
        if ('Snow' in p && p.Snow.intensity > 0) return 'Preparing snow'
    }
}

// Report actual work (target received, uniforms updated, first frame submitted).
// Never change the simulation clock for a purely visual transition.
export function useStreetWeather(active: boolean) {
    const previous = useRef<EffectPhase | undefined>(undefined)
    useEffect(
        () => () => {
            usePreparation.setState({ effect: undefined })
        },
        [active],
    )
    useFrame((_, dt) => {
        if (!active) return
        const frame = frameBuffer.latest(),
            env = frame?.snapshot.environment
        const instant = frame?.run_id !== run || useUI.getState().reviewing || reduceMotion.matches
        run = frame?.run_id
        const phase = effectFor(env)
        const loading = usePreparation.getState()
        if (previous.current !== phase || (instant && loading.effect)) {
            const leavingGlass =
                previous.current === 'Preparing windshield' && phase === 'Preparing rain'
            previous.current = phase
            if (phase && !leavingGlass && !instant && !loading.active && !loading.weather) {
                usePreparation.setState({ effect: { phase, stage: 'requested' } })
                // Paint the status before first-use GPU allocations.
                return
            }
            if (loading.effect) usePreparation.setState({ effect: undefined })
        } else if (loading.effect?.stage === 'requested') {
            usePreparation.setState({ effect: { ...loading.effect, stage: 'rendering' } })
        }
        const alpha = instant ? 1 : 1 - Math.exp(-Math.min(dt, 0.1) * 3.6)
        function approach(current: number, target: number) {
            return Math.abs(target - current) < 0.0001
                ? target
                : MathUtils.lerp(current, target, alpha)
        }
        for (const key of keys) {
            const target = env?.[key] ?? defaults[key]
            if (key === 'sun_azimuth_deg') {
                const delta = MathUtils.euclideanModulo(target - sky[key] + 180, 360) - 180
                sky[key] = MathUtils.euclideanModulo(approach(sky[key], sky[key] + delta), 360)
            } else if (key === 'fog_visibility_m' && !instant) {
                // Equal ratios of visual range, rather than a sudden wall at the
                // end of a 2000 m → 65 m fade. Keep the clear near zone valid.
                sky[key] = Math.exp(approach(Math.log(sky[key]), Math.log(target)))
            } else sky[key] = approach(sky[key], target)
        }
        sky.fog_start_m = Math.min(sky.fog_start_m, sky.fog_visibility_m * 0.999)
        const p = env?.precipitation
        const amounts = p && p !== 'None' ? p : null
        const rain = amounts && 'Rain' in amounts ? amounts.Rain.intensity : 0
        sky.rain = approach(sky.rain, rain)
        // Sunlight can return before the fog closes in. Keep the lamps on
        // across that gap when both presets require dipped beams.
        beams = needsLights(sky.sun_elevation_deg, sky.fog_visibility_m, sky.rain) ||
            (!instant && beams && !!env && needsLights(env.sun_elevation_deg, env.fog_visibility_m, rain))
        sky.snow = approach(sky.snow, amounts && 'Snow' in amounts ? amounts.Snow.intensity : 0)
        sky.dust = approach(
            sky.dust,
            amounts && 'Sandstorm' in amounts ? amounts.Sandstorm.intensity : 0,
        )
        snowCover.value = sky.snow_cover
        sandCover.value = sky.sand_cover
    }, -2)
}

export function finishWeatherFrame(gl: WebGPURenderer) {
    const current = usePreparation.getState().effect
    if (current?.stage !== 'rendering') return
    const effect = { phase: current.phase, stage: 'submitted' as const }
    usePreparation.setState({ effect })
    const finish = () => {
        if (usePreparation.getState().effect === effect)
            usePreparation.setState({ effect: undefined })
    }
    void submitted(gl).then(finish, finish)
}

const patch = mx_noise_float(positionWorld.mul(0.62)).mul(0.33).add(0.89)
export function leafColor(map: Texture) {
    return vec4(
        mix(
            mix(materialColor.rgb, vec3(0.52, 0.38, 0.19), sandCover.mul(0.66)),
            vec3(0.85, 0.91, 0.98),
            snowCover.mul(patch).saturate(),
        ),
        texture(map).a,
    )
}

// Imported plaza paving has its own PBR maps and lies above the procedural ground.
export function weatherSurfaces(group: Group) {
    const converted = new Map<MeshStandardMaterial, MeshStandardNodeMaterial>()
    function surface(m: MeshStandardMaterial) {
        if (!/^(?:Windows )?(Paving|Loam|Lawn|Clipped hedge|Boxwood)(\.|$)/i.test(m.name)) return m
        const previous = converted.get(m)
        if (previous) return previous
        const next = new MeshStandardNodeMaterial()
        MeshStandardMaterial.prototype.copy.call(next, m)
        next.colorNode = mix(
            mix(materialColor.rgb, vec3(0.48, 0.34, 0.17), sandCover.mul(patch).saturate()),
            vec3(0.72, 0.78, 0.84),
            snowCover.mul(patch).saturate(),
        )
        next.normalScale.copy(m.normalScale)
        converted.set(m, next)
        return next
    }
    group.traverse((o) => {
        if (o instanceof Mesh)
            o.material = Array.isArray(o.material) ? o.material.map(surface) : surface(o.material)
    })
    for (const m of converted.keys()) m.dispose()
}
