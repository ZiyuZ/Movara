import { reduceMotion } from '@/lib/reveal'
import { useLayoutEffect, useRef, useState } from 'react'
import { useFrame } from '@react-three/fiber'
import { MathUtils, Scene, Vector2, type Camera } from 'three'
import { MeshBasicNodeMaterial, QuadMesh, RenderTarget, type WebGPURenderer } from 'three/webgpu'

// Retain progress on reversal and cap the jump after a slow GPU frame.
export function advanceFade(amount: number, show: boolean, dt: number, seconds: number) {
    if (reduceMotion.matches) return Number(show)
    const delta = Math.min(dt / seconds, 0.5)
    return MathUtils.clamp(amount + (show ? delta : -delta), 0, 1)
}

export function useLevelTransition(street: boolean) {
    const amount = useRef(0)
    const [leaving, retain] = useState(false)
    useLayoutEffect(() => {
        if (street) retain(true)
    }, [street])
    useFrame((_, dt) => {
        amount.current = advanceFade(amount.current, street, dt, 0.5)
        if (leaving && !amount.current) retain(false)
    }, -0.25)
    return { amount, active: street || leaving }
}

// Both layers use this frame's camera, even when a wheel gesture reverses mid-fade.
export class MapBlend {
    private target = new RenderTarget(1, 1)
    private material = new MeshBasicNodeMaterial({
        map: this.target.texture,
        transparent: true,
        depthTest: false,
        depthWrite: false,
        toneMapped: false,
    })
    private quad = new QuadMesh(this.material)
    private size = new Vector2()
    draw(gl: WebGPURenderer, scene: Scene, camera: Camera, amount: number) {
        if (amount >= 1) return
        const map = scene.getObjectByName('map')
        if (!(map instanceof Scene)) return
        gl.getDrawingBufferSize(this.size)
        this.target.setSize(this.size.x, this.size.y)
        const clear = gl.autoClear
        const previous = gl.getRenderTarget()
        const previousMRT = gl.getMRT()
        try {
            map.visible = true
            gl.setMRT(null)
            gl.setRenderTarget(this.target)
            gl.render(map, camera)
            gl.setRenderTarget(previous)
            map.visible = false
            gl.autoClear = false
            this.material.opacity = 1 - MathUtils.smoothstep(amount, 0, 1)
            this.quad.render(gl)
        } finally {
            map.visible = false
            gl.autoClear = clear
            gl.setRenderTarget(previous)
            gl.setMRT(previousMRT)
        }
    }
    dispose() {
        this.target.dispose()
        this.material.dispose()
    }
}

// A single nonblocking fence on first use, never a synchronous gl.finish().
export async function submitted(renderer: WebGPURenderer) {
    const { backend } = renderer
    if (
        'device' in backend &&
        typeof GPUDevice !== 'undefined' &&
        backend.device instanceof GPUDevice
    )
        return backend.device.queue.onSubmittedWorkDone()
    const gl = renderer.getContext()
    if (!(gl instanceof WebGL2RenderingContext)) return
    const fence = gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0)
    if (!fence) return
    gl.flush()
    try {
        while (!gl.isContextLost() && gl.clientWaitSync(fence, 0, 0) === gl.TIMEOUT_EXPIRED)
            await new Promise(requestAnimationFrame)
    } finally {
        gl.deleteSync(fence)
    }
}
