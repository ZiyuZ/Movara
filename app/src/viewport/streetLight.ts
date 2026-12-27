import {
    AmbientLight,
    Color,
    Data3DTexture,
    LinearFilter,
    MathUtils,
    Vector3,
} from 'three'
import type { Node } from 'three/webgpu'
import {
    Fn,
    float,
    uniform,
    texture3D,
    positionWorld,
    normalWorld,
    vec3,
    vec4,
    mix,
    pmremTexture,
    smoothstep,
} from 'three/tsl'
import { levels, spacing, type Visibility } from './skyVisibility'
import type { makeWeather } from './allWeather'
import type { Skies } from './streetAssets'

// Diffuse bounce from the street and sunlit walls, relit from one filtered
// four-sector probe lookup. No frame history or camera-dependent screen rays.
export function streetLight(probes?: Visibility) {
    const sky = uniform(new Color()),
        sun = uniform(new Color()),
        direction = uniform(new Vector3())
    const ground = uniform(new Color())
    const up = normalWorld.y.mul(0.5).add(0.5)
    let irradiance = mix(ground, sky, up)
    const volume = probes && new Data3DTexture(probes.data, probes.size, probes.size, levels)
    if (probes && volume) {
        volume.minFilter = volume.magFilter = LinearFilter
        volume.needsUpdate = true
        // Bias shading points out of the generating facade to avoid self-occlusion.
        const origin = positionWorld.add(normalWorld.mul((probes.span / probes.size) * 0.8))
        const xz = origin.xz.div(probes.span).add(0.5)
        const altitude = origin.y
            .sub(probes.ground + 1.5)
            .div(spacing)
            .add(0.5)
            .div(levels)
        const walls = texture3D(volume, vec3(xz, altitude)).level(float(0))
        const horizon = walls.mul(smoothstep(0.81, 1.55, altitude).oneMinus())
        const facing = vec4(
            normalWorld.x,
            normalWorld.z,
            normalWorld.x.negate(),
            normalWorld.z.negate(),
        )
            .add(1)
            .mul(0.25)
        const source = vec4(
            direction.x.negate(),
            direction.z.negate(),
            direction.x,
            direction.z,
        ).max(0)
        const blocked = horizon.dot(facing)
        const bounce = horizon
            .mul(source)
            .dot(facing)
            .mul(sun)
            .mul(vec3(0.44, 0.39, 0.33))
        irradiance = irradiance.mul(blocked.mul(-0.75).add(1)).add(bounce)
    }
    const light = Object.assign(new AmbientLight(), { colorNode: irradiance })
    return {
        light,
        update(
            fill: Color,
            intensity: number,
            solar: Vector3,
            direct: Color,
            power: number,
            wet: number,
        ) {
            sky.value.copy(fill).multiplyScalar(intensity)
            sun.value.copy(direct).multiplyScalar(power)
            direction.value.copy(solar)
            ground.value
                .copy(sun.value)
                .multiplyScalar(Math.max(0, solar.y) * 0.17 * (1 - wet * 0.55))
                .addScalar(intensity * 0.41)
        },
        dispose() {
            light.dispose()
            volume?.dispose()
        },
    }
}

// Three supplies a different incident direction for diffuse, specular and
// clearcoat IBL. Keep the same PMREM for rays outside the weather camera.
type EnvironmentContext = { getUV(): Node<'vec3'>; getTextureLevel(): Node<'float'> }
export function environmentLight(
    fallback: (ray: Node<'vec3'>, rough: Node<'float'>) => Node<'vec3'>,
    skies?: Skies,
    weather?: Awaited<ReturnType<typeof makeWeather>>,
) {
    const probe = skies && pmremTexture(skies.day)
    const dusk = skies && pmremTexture(skies.dusk)
    const daylight = uniform(1),
        cloud = uniform(0),
        gain = uniform(1)
    const node = Fn(({ context }) => {
        const ctx = context as EnvironmentContext
        const ray = ctx.getUV(),
            rough = ctx.getTextureLevel()
        const base = dusk && probe ? mix(dusk, probe, daylight) : fallback(ray, rough)
        const reflected = mix(base, vec3(base.dot(vec3(0.213, 0.715, 0.072))), cloud.mul(0.66))
        if (!weather || ray === normalWorld) return reflected
        const live = weather.reflection(ray)
        const weight = smoothstep(0.15, 0.56, rough).oneMinus().mul(live.weight)
        return mix(reflected, live.color.mul(gain), weight)
    })()
    return {
        node,
        update(alt: number, overcast: number, intensity: number) {
            daylight.value = MathUtils.smoothstep(alt, 0.02, 0.43)
            cloud.value = overcast
            gain.value = 0.94 / Math.max(0.06, intensity)
        },
        dispose() {
            probe?.dispose()
            dusk?.dispose()
        },
    }
}
