import { useFrame } from '@react-three/fiber'
import { MathUtils, Mesh, MeshStandardMaterial, type Texture, type Group } from 'three'
import { MeshStandardNodeMaterial } from 'three/webgpu'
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
export function lowBeamsOn() {
    return sky.sun_elevation_deg < 10 || sky.fog_visibility_m < 180 || sky.rain >= 0.5
}
const defaults = { ...sky }
export const snowCover = uniform(0),
    sandCover = uniform(0)
const reduceMotion = window.matchMedia('(prefers-reduced-motion: reduce)')
let run: string | undefined
const listeners = new Set<() => void>()
export function subscribeWeather(fn: () => void) {
    listeners.add(fn)
    return () => {
        listeners.delete(fn)
    }
}
export function precipitationMask() {
    return Number(sky.rain > 0.001) + 2 * Number(sky.snow > 0.001)
}

export function useStreetWeather(active: boolean) {
    useFrame((_, dt) => {
        if (!active) return
        const frame = frameBuffer.latest(),
            env = frame?.snapshot.environment
        const instant = frame?.run_id !== run || useUI.getState().reviewing || reduceMotion.matches
        run = frame?.run_id
        const alpha = instant ? 1 : 1 - Math.exp(-dt * 4.5)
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
            } else sky[key] = approach(sky[key], target)
        }
        const before = precipitationMask()
        const p = env?.precipitation
        const amounts = p && p !== 'None' ? p : null
        sky.rain = approach(sky.rain, amounts && 'Rain' in amounts ? amounts.Rain.intensity : 0)
        sky.snow = approach(sky.snow, amounts && 'Snow' in amounts ? amounts.Snow.intensity : 0)
        sky.dust = approach(
            sky.dust,
            amounts && 'Sandstorm' in amounts ? amounts.Sandstorm.intensity : 0,
        )
        snowCover.value = sky.snow_cover
        sandCover.value = sky.sand_cover
        if (before !== precipitationMask()) for (const listener of listeners) listener()
    }, -2)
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
        if (!/^(Paving|Loam|Lawn|Clipped hedge|Boxwood)(\.|$)/i.test(m.name)) return m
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
