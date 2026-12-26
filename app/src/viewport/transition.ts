import { useLayoutEffect, useRef, useMemo, useState } from 'react'
import { useFrame } from '@react-three/fiber'
import { MathUtils, Scene, Vector2, type Camera } from 'three'
import { MeshBasicNodeMaterial, QuadMesh, RenderTarget, type WebGPURenderer } from 'three/webgpu'

export function useLevelTransition(street: boolean) {
    const reduced = useMemo(() => matchMedia('(prefers-reduced-motion: reduce)'), [])
    const amount = useRef(0)
    const [leaving, retain] = useState(false)
    useLayoutEffect(() => {
        if (street) retain(true)
    }, [street])
    useFrame((_, dt) => {
        const delta = reduced.matches ? 1 : Math.min(dt / 0.5, 0.5)
        amount.current = MathUtils.clamp(amount.current + (street ? delta : -delta), 0, 1)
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
        try {
            map.visible = true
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
