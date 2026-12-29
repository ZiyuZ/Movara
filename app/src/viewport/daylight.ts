import { type PerspectiveCamera, DirectionalLight, MathUtils, Vector3 } from 'three'
import { CSMShadowNode } from 'three/addons/csm/CSMShadowNode.js'
import type { LightingQuality } from '@/store/preferences'

// Shadow cameras see both normal stage objects (layer zero) and simplified
// casters. Street, picking and mirror cameras stay on the normal layer.
export const shadowOnly = 3

// Clear-weather haze is concentrated near the ground. A survey camera several
// kilometres above it would otherwise lose the whole network to the horizontal
// visibility cutoff. Keep street views, the horizon and deliberate fog intact.
export function hazeSpan(visibility: number, start: number, height: number, down: number) {
    const span = Math.max(1, visibility - start)
    if (height <= 100 || down <= 0.15 || visibility <= 950) return span
    const overview = MathUtils.smoothstep(down, 0.15, 0.8)
    const clear = MathUtils.smoothstep(visibility, 950, 2000)
    // Limit clear overhead views to about 1/7 optical depth at high altitude.
    return span + 7 * (height - 100) * overview * clear
}

export function sunlight(quality: LightingQuality) {
    const light = new DirectionalLight()
    const shadow = light.shadow
    light.castShadow = quality !== 'performance'
    shadow.camera.layers.enable(shadowOnly)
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
    const axis = new Vector3(),
        right = new Vector3(),
        up = new Vector3()
    const texel = (shadow.camera.right - shadow.camera.left) / resolution
    function snap(direction: Vector3) {
        const coordinate = light.target.position.dot(direction)
        const delta = Math.round(coordinate / texel) * texel - coordinate
        light.target.position.addScaledVector(direction, delta)
        light.position.addScaledVector(direction, delta)
    }
    function update(camera: PerspectiveCamera, cloud: number) {
        shadow.radius = 0.92 + cloud * 1.95
        // CSM already snaps each cascade to its texels. Stabilise the single
        // shadow map in the light's image plane as the camera pans too.
        if (!cascades && light.castShadow) {
            axis.subVectors(light.position, light.target.position).normalize()
            right.crossVectors(shadow.camera.up, axis).normalize()
            up.crossVectors(axis, right)
            snap(right)
            snap(up)
        }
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
    function shadowUpdates(enabled: boolean) {
        shadow.autoUpdate = enabled
        if (!cascades) return
        for (const slice of cascades.lights) if (slice.shadow) slice.shadow.autoUpdate = enabled
    }
    return { light, update, shadowUpdates, dispose }
}
