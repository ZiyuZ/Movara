import { windshield } from './windshield'
import { Vector2, AgXToneMapping, NoToneMapping, type PerspectiveCamera, type Scene } from 'three'
import { RenderPipeline, type Node, type WebGPURenderer } from 'three/webgpu'
import {
    getViewPosition,
    uv,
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
    screenSize,
    vec3,
    vec2,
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
    transmission: (distance: Node<'float'>) => Node<'float'>,
) {
    const ultra = quality === 'ultra'
    // Resolve subpixel geometry (railings, mullions, leaves) in the scene pass.
    // Post-process SMAA cannot recover lines missed by a single raster sample.
    const samples = renderer.samples
    // Later passes only read resolved colours. Depth is still used by AO and SSR.
    const base = pass(scene, camera, { samples, storeMultisampledColorBuffer: false })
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
    // Apply the same sight range to screen-space detail added after material fog.
    const position = getViewPosition(uv(), depth, uniform(camera.projectionMatrixInverse))
    const contrastLeft = transmission(position.length())
    const occlusion = ao(depth, surface, camera)
    occlusion.resolutionScale = ultra ? 0.75 : 0.5
    occlusion.samples.value = ultra ? 15 : 9
    occlusion.radius.value = 1.32
    occlusion.thickness.value = 1.1
    resources.push(occlusion)
    const visibility = occlusion.getTextureNode().r
    // Leave direct highlights and emissive lamps intact.
    const ambient = smoothstep(0.4, 1.6, safe.r.max(safe.g).max(safe.b)).oneMinus()
    light = light.mul(mix(1, visibility, ambient.mul(0.58).mul(contrastLeft)))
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
        light = light.add(reflections.getTextureNode().rgb.mul(gloss).mul(contrastLeft))
    }
    const glow = bloom(safe, 0.29, 0.24, 2.1)
    // Bloom runs at half resolution. Extract highlights at the four source
    // pixels before averaging so thin moving lamps cannot cross the threshold
    // just because they straddle two downsample cells.
    glow.highPassFn = ({ threshold }) => {
        const half = vec2(0.25).div(screenSize)
        function highlight(x: number, y: number) {
            const color = hdr.sample(uv().add(half.mul(vec2(x, y)))).rgb
            const value = luminance(color)
            const weight = value.sub(threshold).div(value.max(0.001)).saturate()
            return color.length().lessThan(65000).select(color.mul(weight), vec3(0))
        }
        const top = highlight(-1, -1).add(highlight(1, -1))
        const bottom = highlight(-1, 1).add(highlight(1, 1))
        return vec4(top.add(bottom).mul(0.25), 1)
    }
    resources.push(glow)
    light = light.add(glow.rgb)
    // Apply filmic tone mapping exactly once, without altering the 2D renderer.
    const exposure = uniform(1.3)
    const film = toneMapping(AgXToneMapping, exposure, vec4(light.rgb, 1))
    // Preserve the black point and white shoulder while lifting dark details.
    const contrast = film.rgb.mul(film.rgb.oneMinus().mul(film.rgb.sub(0.34)).mul(0.38).add(1))
    const graded = mix(luminance(contrast), contrast, 1.09).saturate()
    const aa = ultra || quality === 'high' ? smaa(vec4(graded.rgb, 1)) : null
    if (aa) resources.push(aa)
    const glass = aa ? windshield(aa.getTextureNode()) : undefined
    if (glass) resources.push(glass)
    const image = glass?.output ?? vec4(graded.rgb, 1)
    const pipeline = new RenderPipeline(
        renderer,
        renderOutput(image, NoToneMapping, renderer.outputColorSpace),
    )
    pipeline.outputColorTransform = false
    return {
        mrt: base.getMRT(),
        image,
        glass,
        exposure,
        // PassNode.compileAsync omits the renderer progress callback. Bind the same
        // targets here, then let the caller restore the map while compilation yields.
        bindForCompile() {
            const size = renderer.getDrawingBufferSize(new Vector2())
            base.renderTarget.samples = samples
            base.setSize(size.width, size.height)
            renderer.setRenderTarget(base.renderTarget)
            renderer.setMRT(base.getMRT())
        },
        render: () => pipeline.render(),
        dispose() {
            pipeline.dispose()
            for (const resource of resources) resource.dispose()
            base.dispose()
        },
    }
}
