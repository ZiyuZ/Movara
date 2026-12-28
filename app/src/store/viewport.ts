import { addAfterEffect } from '@react-three/fiber'
import { toMovara, toThree } from '@/lib/coords'
import type { NetworkView, Vec3, ViewportState } from '@/generated'
import type { Camera, Vector3 } from 'three'
import { useCamera } from './camera'
import { useUI } from './uiStore'
import { useBackend } from './preferences'

interface Viewport {
    canvas: HTMLCanvasElement
    lens: Camera
    network: NetworkView
    center: Vector3
    camera: { eye: Vector3; target: Vector3; ready: boolean; moving: boolean }
    transition: { current: number }
}
let current: Viewport | undefined
export function mountViewport(view: Viewport) {
    current = view
    return () => {
        if (current === view) current = undefined
    }
}
export function rendered(network: NetworkView | undefined) {
    return !!current?.camera.ready && current.network === network
}
export function screenPath(points: Vec3[]) {
    if (!current?.camera.ready) return []
    const { canvas, center, lens } = current
    const width = canvas.clientWidth,
        height = canvas.clientHeight
    return points.map((p) => {
        const { x, y } = toThree(p).sub(center).project(lens)
        return [((1 + x) * width) / 2, ((1 - y) * height) / 2]
    })
}
export function projectScreen(p: Vec3): [number, number] | null {
    if (!current?.camera.ready) return null
    const { canvas, center, lens } = current
    const v = toThree(p).sub(center).project(lens)
    if (v.z < -1 || v.z > 1) return null
    return [((1 + v.x) * canvas.clientWidth) / 2, ((1 - v.y) * canvas.clientHeight) / 2]
}
export function canvasRect(): DOMRect | null {
    return current?.canvas.getBoundingClientRect() ?? null
}
export function cameraReady() {
    return current?.camera.ready && !current.camera.moving
}
export function settled() {
    return cameraReady() && current?.transition.current === (useCamera.getState().street ? 1 : 0)
}
export function viewportState(): ViewportState {
    const { projectId, sessionId, mode } = useUI.getState()
    const { projection, view } = useCamera.getState()
    function world(key: 'eye' | 'target'): [number, number, number] | null {
        if (!current?.camera.ready) return null
        const { x, y, z } = toMovara(
            (key === 'eye' ? current.lens.position : current.camera.target)
                .clone()
                .add(current.center),
        )
        return [x, y, z]
    }
    return {
        project_id: projectId ?? null,
        session_id: sessionId ?? null,
        mode,
        projection,
        ortho: view === 'ortho',
        backend: useBackend.getState().name ?? null,
        width: current?.canvas.width ?? 0,
        height: current?.canvas.height ?? 0,
        eye: world('eye'),
        target: world('target'),
    }
}

// The default framebuffer is only guaranteed to survive until the browser composites it.
// R3F runs after-effects synchronously after both the direct and postprocessed render paths.
export function capture(signal: AbortSignal) {
    return new Promise<{ image: Blob; state: ViewportState }>((resolve, reject) => {
        signal.throwIfAborted()
        const cancel = () => {
            remove()
            reject(signal.reason)
        }
        const remove = addAfterEffect(() => {
            remove()
            signal.removeEventListener('abort', cancel)
            const state = viewportState()
            if (!current || !state.width || !state.height)
                return reject(Error('No rendered network'))
            try {
                current.canvas.toBlob(
                    (image) =>
                        image ? resolve({ image, state }) : reject(Error('PNG encoding failed')),
                    'image/png',
                )
            } catch (e) {
                reject(e)
            }
        })
        signal.addEventListener('abort', cancel, { once: true })
    })
}
