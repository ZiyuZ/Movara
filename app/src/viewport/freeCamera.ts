import { MathUtils, Vector3 } from 'three'
import { changeView, useCamera } from '@/store/camera'
import { useUI } from '@/store/uiStore'
import type { CameraBuildings } from './cameraBuildings'

const movement = new Set(['KeyW', 'KeyA', 'KeyS', 'KeyD', 'KeyQ', 'KeyE'])
const editing =
    'input,textarea,select,[contenteditable=true],[role=combobox],[role=slider],[role=menu],[role=listbox],[role=dialog]'

// Use wall time, including while paused or reviewing a recording. No pointer
// lock or global mouse interception. Drive mode owns the driving keys.
export function freeCamera() {
    const pressed = new Set<string>()
    const velocity = new Vector3()
    const delta = new Vector3()
    const right = new Vector3()
    const forward = new Vector3()
    let dx = 0,
        dy = 0,
        wheel = 0
    let drag: number | undefined
    let fast = false

    function clear() {
        pressed.clear()
        velocity.set(0, 0, 0)
        drag = undefined
        fast = false
        dx = dy = wheel = 0
    }
    function blocked() {
        const ui = useUI.getState()
        return (
            ui.mode === 'drive' ||
            ui.settings ||
            ui.shortcuts ||
            ui.palette ||
            document.hidden ||
            document.activeElement?.closest(editing) ||
            document.querySelector('[role="dialog"], [role="alertdialog"]')
        )
    }

    function attach(canvas: HTMLCanvasElement) {
        const abort = new AbortController()
        const options = { signal: abort.signal }
        const active = () => useCamera.getState().view === 'fly'
        window.addEventListener(
            'keydown',
            (e) => {
                if (e.defaultPrevented || e.isComposing || e.altKey || e.ctrlKey || e.metaKey)
                    return
                if (blocked()) return clear()
                if (e.code === 'Escape' && active()) {
                    changeView('perspective')
                    e.preventDefault()
                    return
                }
                fast = e.shiftKey
                if (!movement.has(e.code)) return
                if (!active()) {
                    const { view, street } = useCamera.getState()
                    if (
                        e.repeat ||
                        !street ||
                        view !== 'perspective' ||
                        useUI.getState().mode !== 'simulate'
                    )
                        return
                    changeView('fly')
                }
                pressed.add(e.code)
                e.preventDefault()
            },
            options,
        )
        window.addEventListener(
            'keyup',
            (e) => {
                fast = e.shiftKey
                pressed.delete(e.code)
            },
            options,
        )
        window.addEventListener('blur', clear, options)
        document.addEventListener('visibilitychange', clear, options)
        canvas.addEventListener(
            'pointerdown',
            (e) => {
                if (e.button !== 2 || !active()) return
                drag = e.pointerId
                canvas.setPointerCapture(e.pointerId)
                e.preventDefault()
            },
            options,
        )
        canvas.addEventListener(
            'pointermove',
            (e) => {
                if (drag !== e.pointerId || !(e.buttons & 2)) return
                dx += e.movementX
                dy += e.movementY
            },
            options,
        )
        canvas.addEventListener(
            'lostpointercapture',
            () => {
                drag = undefined
            },
            options,
        )
        canvas.addEventListener(
            'wheel',
            (e) => {
                if (!active() || e.ctrlKey || e.metaKey) return
                wheel -= MathUtils.clamp(e.deltaY * (e.deltaMode ? 0.25 : 0.012), -3, 3)
                e.preventDefault()
            },
            { ...options, passive: false },
        )
        const stop = useCamera.subscribe((s, prev) => {
            if (prev.view === 'fly' && s.view !== 'fly') clear()
        })
        return () => {
            abort.abort()
            stop()
            clear()
        }
    }

    function update(
        eye: Vector3,
        look: Vector3,
        height: number,
        floor: number,
        time: number,
        buildings?: CameraBuildings,
    ) {
        if ((pressed.size || drag !== undefined) && blocked()) clear()
        forward.subVectors(look, eye).normalize()
        const yaw = Math.atan2(forward.x, -forward.z) + dx * 0.003
        const pitch = MathUtils.clamp(Math.asin(forward.y) - dy * 0.003, -1.56, 1.56)
        right.set(Math.cos(yaw), 0, Math.sin(yaw))
        forward.set(
            Math.sin(yaw) * Math.cos(pitch),
            Math.sin(pitch),
            -Math.cos(yaw) * Math.cos(pitch),
        )
        const axis = (pos: string, neg: string) =>
            Number(pressed.has(pos)) - Number(pressed.has(neg))
        const dt = Math.min(time, 0.1)
        const speed = MathUtils.clamp(height * 0.65, 6, 140) * (fast ? 4 : 1)
        delta
            .copy(forward)
            .multiplyScalar(axis('KeyW', 'KeyS'))
            .addScaledVector(right, axis('KeyD', 'KeyA'))
        delta.y += axis('KeyE', 'KeyQ')
        velocity.lerp(delta.normalize().multiplyScalar(speed), -Math.expm1(-15 * dt))
        if (!pressed.size && velocity.lengthSq() < 0.0001) velocity.set(0, 0, 0)
        delta
            .copy(velocity)
            .multiplyScalar(dt)
            .addScaledVector(forward, (wheel * speed) / 6)
        if (buildings) buildings.move(eye, delta)
        else eye.add(delta)
        eye.y = Math.max(floor + 0.25, eye.y)
        look.copy(eye).addScaledVector(forward, 10)
        dx = dy = wheel = 0
        return velocity.lengthSq() > 0 || drag !== undefined
    }
    return { attach, update }
}
