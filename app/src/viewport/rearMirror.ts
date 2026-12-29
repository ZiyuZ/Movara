import { motorcycle } from '@/store/actorAssets'
import { aimMirror, mirrorCamera, mirrorSides } from './streetVisibility'
import {
    MathUtils,
    AgXToneMapping,
    NoToneMapping,
    LinearSRGBColorSpace,
    SRGBColorSpace,
    HalfFloatType,
    Vector4,
    RenderTarget,
    Vector3,
    type Scene,
    type Object3D,
} from 'three'
import { QuadMesh, MeshBasicNodeMaterial, type WebGPURenderer } from 'three/webgpu'
import { renderOutput, texture, toneMapping, uv, vec2 } from 'three/tsl'
import { cameraReady } from '@/store/viewport'
import { readouts } from '@/store/camera'
import { useUI } from '@/store/uiStore'
import { actorPose, sampleForRender } from './pose'
import type { streetPipeline } from './streetPipeline'
import { advanceFade } from './transition'
import type { sunlight } from './daylight'

type Pipeline = ReturnType<typeof streetPipeline> | null

function mirror(side: number, pipeline: Pipeline) {
    const camera = mirrorCamera(side)
    const target = new RenderTarget(side ? 224 : 448, 112, {
        type: HalfFloatType,
        count: pipeline ? 2 : 1,
    })
    target.texture.name = 'output'
    if (pipeline) target.textures[1].name = 'surface'
    const material = new MeshBasicNodeMaterial({ depthTest: false, depthWrite: false, transparent: true, fog: false })
    const reflected = texture(target.texture, vec2(uv().x.oneMinus(), uv().y))
    const image = pipeline
        ? toneMapping(AgXToneMapping, pipeline.exposure, reflected).rgb
        : reflected.rgb
    material.colorNode = renderOutput(image, NoToneMapping, SRGBColorSpace).rgb
    // Use a screen pass like the main compositor. Resolving a separate MSAA
    // buffer over the screen would erase the main view on WebGPU.
    const pane = new QuadMesh(material)
    return { camera, target, side, pane, material }
}

// Share the world and its shadow maps. On a normal 60 Hz display refresh one
// camera per frame, keeping all three views live at 20 Hz without CPU readback.
export function rearMirror(pipeline: Pipeline) {
    const views = mirrorSides.map((side) => mirror(side, pipeline))
    const viewport = new Vector4()
    const point = new Vector3()
    let last = -Infinity,
        run = '',
        actor = -1,
        lastTime = 0,
        pending = 0,
        filled = 0,
        next = 0
    let progress = 0
    function hide() {
        progress = 0
        filled = 0
        if (readouts.mirror?.dataset.ready) delete readouts.mirror.dataset.ready
    }
    return {
        hide,
        draw(
            gl: WebGPURenderer,
            scene: Scene,
            center: Vector3,
            sun: ReturnType<typeof sunlight>,
            enabled: boolean,
            dt: number,
            hiddenBody?: Object3D,
        ) {
            if (!enabled && !progress) {
                if (filled) hide()
                return
            }
            const slot = readouts.mirror
            const sample = sampleForRender()
            if (!slot || !sample) return hide()
            if (!progress && !cameraReady()) return
            const pose = actorPose(sample, center, point, useUI.getState().entityId)
            const vehicle = pose?.actor
            if (
                !pose ||
                !vehicle ||
                !('Rectangle' in vehicle.footprint) ||
                vehicle.kind === 'Cyclist' || motorcycle(vehicle.vehicle_body)
            )
                return hide()
            const { length, width } = vehicle.footprint.Rectangle
            const now = performance.now()
            const time = sample.time
            const clear = gl.autoClear,
                color = gl.outputColorSpace,
                tone = gl.toneMapping
            const previous = gl.getRenderTarget(),
                mrt = gl.getMRT()
            gl.getViewport(viewport)
            try {
                // Fill one mirror per frame even on entry. Never present a
                // previous vehicle's image while the other views are warming.
                if (run !== sample.to.run_id || actor !== vehicle.id || time < lastTime) hide()
                // Drain the other two views after the last tick of a pause, seek or single step.
                if (time !== lastTime) pending = views.length
                if (enabled && (filled < views.length || (pending && now - last >= 15))) {
                    pending = Math.max(0, pending - 1)
                    last = now
                    lastTime = time
                    run = sample.to.run_id
                    actor = vehicle.id
                    const { yaw, pitch } = pose
                    gl.setMRT(pipeline?.mrt ?? null)
                    sun.shadowUpdates(false)
                    // The main pass has just updated the world, including the
                    // hidden car. Only the independent mirror camera moves.
                    const updateWorld = scene.matrixWorldAutoUpdate
                    scene.matrixWorldAutoUpdate = false
                    // The bonnet view hides the car only from the forward eye.
                    if (hiddenBody) hiddenBody.visible = true
                    try {
                        const { side, camera, target } = views[next]
                        next = (next + 1) % views.length
                        aimMirror(camera, side, { point, yaw, pitch, length, width, height: vehicle.height })
                        gl.setRenderTarget(target)
                        gl.render(scene, camera)
                        if (filled < views.length) filled++
                    } finally {
                        if (hiddenBody) hiddenBody.visible = false
                        scene.matrixWorldAutoUpdate = updateWorld
                        sun.shadowUpdates(true)
                    }
                    gl.setMRT(mrt)
                    gl.setRenderTarget(previous)
                }
                if (filled < views.length) return
                // The glass and DOM rim share one reversible fade clock.
                progress = advanceFade(progress, enabled, dt, enabled ? 0.32 : 0.22)
                if (!progress) return hide()
                const reveal = MathUtils.smoothstep(progress, 0, 1)
                const scale = 0.82 + 0.18 * reveal
                gl.toneMapping = NoToneMapping
                gl.outputColorSpace = LinearSRGBColorSpace
                gl.autoClear = false
                for (let i = 0; i < views.length; i++) {
                    const frame = slot.children[i]
                    if (!(frame instanceof HTMLElement) || !frame.offsetWidth) continue
                    const w = frame.offsetWidth, h = frame.offsetHeight
                    views[i].material.opacity = reveal
                    gl.setViewport(
                        slot.offsetLeft + frame.offsetLeft + (w * (1 - scale)) / 2,
                        slot.offsetTop + frame.offsetTop + (h * (1 - scale)) / 2,
                        w * scale,
                        h * scale,
                    )
                    views[i].pane.render(gl)
                }
                if (slot.style.getPropertyValue('--reveal') !== String(reveal)) {
                    slot.style.setProperty('--reveal', String(reveal))
                    slot.style.setProperty('--mirror-scale', String(scale))
                }
                if (!slot.dataset.ready) slot.dataset.ready = 'true'
            } finally {
                gl.setViewport(viewport)
                gl.autoClear = clear
                gl.outputColorSpace = color
                gl.toneMapping = tone
                gl.setMRT(mrt)
                gl.setRenderTarget(previous)
            }
        },
        dispose() {
            hide()
            for (const { target, material } of views) {
                target.dispose()
                material.dispose()
            }
        },
    }
}
