import { AgXToneMapping, NoToneMapping, type PerspectiveCamera, type Scene } from 'three'
import { RenderPipeline, type WebGPURenderer } from 'three/webgpu'
import {
    mix,
    luminance,
    sample,
    mrt,
    normalView,
    output,
    pass,
    renderOutput,
    roughness,
    smoothstep,
    toneMapping,
    uniform,
    vec4,
} from 'three/tsl'
import { bloom } from 'three/addons/tsl/display/BloomNode.js'
import { ao } from 'three/addons/tsl/display/GTAONode.js'
import { smaa } from 'three/addons/tsl/display/SMAANode.js'
import { ssr } from 'three/addons/tsl/display/SSRNode.js'
import type { LightingQuality } from '@/store/preferences'

export function streetPipeline(
    renderer: WebGPURenderer,
    scene: Scene,
    camera: PerspectiveCamera,
    quality: Exclude<LightingQuality, 'performance'>,
) {
    const ultra = quality === 'ultra'
    const base = pass(scene, camera)
    const hdr = base.getTextureNode()
    // Reject invalid HDR samples before they spread into neighbouring pixels.
    const safe = hdr.rgb
        .length()
        .lessThan(65000)
        .select(hdr, vec4(0, 0, 0, 1))
    let light = safe.rgb
    const resources: { dispose(): void }[] = []

    // Collect normals and material roughness in the opaque pass. No geometry prepass.
    base.setMRT(mrt({ output, surface: vec4(normalView, roughness) }))
    const surface = base.getTextureNode('surface')
    const depth = base.getTextureNode('depth')
    const occlusion = ao(depth, surface, camera)
    occlusion.resolutionScale = ultra ? 0.75 : 0.5
    occlusion.samples.value = ultra ? 15 : 9
    occlusion.radius.value = 1.32
    occlusion.thickness.value = 1.1
    resources.push(occlusion)
    const visibility = occlusion.getTextureNode().r
    // Leave direct highlights and emissive lamps intact.
    const ambient = smoothstep(0.4, 1.6, safe.r.max(safe.g).max(safe.b)).oneMinus()
    light = light.mul(mix(1, visibility, ambient.mul(0.58)))
    if (ultra) {
        // Only glossy surfaces contribute. Basic/unlit materials have no roughness.
        const gloss = smoothstep(0.22, 0.42, surface.a)
            .oneMinus()
            .mul(smoothstep(0.01, 0.055, surface.a))
        const reflections = ssr(
            hdr,
            depth,
            sample((uv) => surface.sample(uv).xyz),
            { camera, metalnessNode: gloss, roughnessNode: surface.a, binaryRefine: true },
        )
        reflections.resolutionScale = 0.5
        reflections.maxDistance.value = 52
        reflections.thickness.value = 0.38
        reflections.quality.value = 0.46
        reflections.intensity.value = 0.38
        resources.push(reflections)
        light = light.add(reflections.getTextureNode().rgb.mul(gloss))
    }
    const glow = bloom(safe, 0.29, 0.24, 2.1)
    glow.smoothWidth.value = 0.16
    resources.push(glow)
    light = light.add(glow.rgb)
    // Apply filmic tone mapping exactly once, without altering the 2D renderer.
    const exposure = uniform(1.3)
    const film = toneMapping(AgXToneMapping, exposure, vec4(light.rgb, 1))
    const contrast = film.rgb.pow(1.23).mul(1.2)
    const graded = mix(luminance(contrast), contrast, 1.15).saturate()
    const aa = ultra || quality === 'high' ? smaa(vec4(graded.rgb, 1)) : null
    if (aa) resources.push(aa)
    const image = aa ?? vec4(graded.rgb, 1)
    const pipeline = new RenderPipeline(
        renderer,
        renderOutput(image, NoToneMapping, renderer.outputColorSpace),
    )
    pipeline.outputColorTransform = false
    return {
        image,
        exposure,
        prepare: () => base.compileAsync(renderer),
        render: () => pipeline.render(),
        dispose() {
            pipeline.dispose()
            for (const resource of resources) resource.dispose()
            base.dispose()
        },
    }
}
