import {
    type PerspectiveCamera,
    Color,
    DataTexture,
    DataUtils,
    DirectionalLight,
    EquirectangularReflectionMapping,
    HalfFloatType,
    MathUtils,
    RGBAFormat,
} from 'three'
import { CSMShadowNode } from 'three/addons/csm/CSMShadowNode.js'
import type { LightingQuality } from '@/store/preferences'

// Radiance in linear RGB. Rotate the environment with the sun's azimuth
// without rebuilding its filtered mip chain on every camera frame.
export function skyProbe() {
    const w = 256,
        h = 128
    const pixels = new Uint16Array(w * h * 4)
    const map = new DataTexture(pixels, w, h, RGBAFormat, HalfFloatType)
    map.mapping = EquirectangularReflectionMapping
    const sky = new Color(),
        ground = new Color('#736e62')
    const horizontal = Float32Array.from({ length: w }, (_, i) =>
        Math.cos(((i + 0.5) / w - 0.5) * 2 * Math.PI),
    )
    let altitude = NaN,
        cover = NaN,
        lastUpdate = -Infinity
    function update(angle: number, cloud: number, horizon: Color, zenith: Color, sun: Color) {
        if (altitude === angle && cover === cloud) return
        // Coalesce small slider changes. Always bake the last value once input settles.
        const now = performance.now()
        if (
            now - lastUpdate < 120 &&
            Math.abs(altitude - angle) < 0.045 &&
            Math.abs(cover - cloud) < 0.06
        )
            return
        lastUpdate = now
        altitude = angle
        cover = cloud
        const direct = MathUtils.smoothstep(angle, 0, 0.14) * (1 - cloud) ** 2
        const day = MathUtils.smoothstep(angle, -0.16, 0.27)
        const sx = Math.cos(angle),
            sy = Math.sin(angle)
        for (let j = 0; j < h; j++) {
            const latitude = ((j + 0.5) / h - 0.5) * Math.PI
            const y = Math.sin(latitude),
                r = Math.cos(latitude)
            if (y < 0) sky.copy(ground).multiplyScalar(0.075 + day * 0.71)
            else
                sky.copy(horizon)
                    .lerp(zenith, 1 - Math.exp(-3 * y))
                    .multiplyScalar(1.65)
            for (let i = 0; i < w; i++) {
                const x = r * horizontal[i]
                const d = Math.max(0, x * sx + y * sy)
                const highlight =
                    y > 0 ? direct * (Math.pow(d, 32) * 1.6 + Math.pow(d, 950) * 22) : 0
                const k = (j * w + i) * 4
                pixels[k] = DataUtils.toHalfFloat(sky.r + sun.r * highlight)
                pixels[k + 1] = DataUtils.toHalfFloat(sky.g + sun.g * highlight)
                pixels[k + 2] = DataUtils.toHalfFloat(sky.b + sun.b * highlight)
                pixels[k + 3] = DataUtils.toHalfFloat(1)
            }
        }
        map.needsUpdate = true
        map.needsPMREMUpdate = true
    }
    return { map, update }
}

export function sunlight(quality: LightingQuality) {
    const light = new DirectionalLight()
    const shadow = light.shadow
    light.castShadow = quality !== 'performance'
    const resolution = quality === 'ultra' ? 3072 : 2048
    shadow.mapSize.set(resolution, resolution)
    Object.assign(shadow.camera, {
        left: -62,
        right: 62,
        top: 62,
        bottom: -62,
        near: 0.5,
        far: 650,
    })
    shadow.camera.updateProjectionMatrix()
    shadow.normalBias = 0.022
    shadow.bias = -0.0001
    const range = quality === 'ultra' ? 310 : 235
    const cascades =
        quality === 'performance' || quality === 'balanced'
            ? null
            : new CSMShadowNode(light, {
                  cascades: quality === 'high' ? 3 : 4,
                  maxFar: range,
                  lightMargin: 115,
              })
    if (cascades) {
        cascades.fade = true
        shadow.shadowNode = cascades
    }
    let aspect = 0,
        near = 0,
        fov = 0
    function update(camera: PerspectiveCamera, cloud: number) {
        shadow.radius = 0.92 + cloud * 1.95
        if (!cascades?.camera) return
        // Aerial views need the last cascade to reach the street below.
        const far = MathUtils.clamp(camera.position.y * 1.85, range, 1200)
        if (
            camera.aspect !== aspect ||
            camera.fov !== fov ||
            camera.near !== near ||
            far !== cascades.maxFar
        ) {
            cascades.maxFar = far
            aspect = camera.aspect
            fov = camera.fov
            near = camera.near
            cascades.updateFrustums()
        }
        for (const slice of cascades.lights) if (slice.shadow) slice.shadow.radius = shadow.radius
    }
    function dispose() {
        if (cascades) {
            for (const slice of cascades.lights) slice.shadow?.dispose()
            cascades.dispose()
        }
        light.dispose()
    }
    return { light, update, dispose }
}
