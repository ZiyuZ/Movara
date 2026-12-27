import { type PerspectiveCamera, DirectionalLight, MathUtils } from 'three'
import { CSMShadowNode } from 'three/addons/csm/CSMShadowNode.js'
import type { LightingQuality } from '@/store/preferences'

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
    function shadowUpdates(enabled: boolean) {
        shadow.autoUpdate = enabled
        if (!cascades) return
        for (const slice of cascades.lights) if (slice.shadow) slice.shadow.autoUpdate = enabled
    }
    return { light, update, shadowUpdates, dispose }
}
