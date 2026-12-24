import { useLayoutEffect, useRef } from 'react'
import { useThree } from '@react-three/fiber'
import { Plane, Raycaster, Vector2, Vector3 } from 'three'
import { MapLabel } from '@/viewport/Labels'
import { DraftLine } from './DraftLine'

// Resolve the drag on the handle's elevation plane. Keep capture off the camera canvas.
export function DragHandle({
    origin,
    point,
    label,
    preview,
    commit,
}: {
    origin: Vector3
    point: Vector3
    label: string
    preview: (v?: Vector3) => void
    commit: (v: Vector3) => void
}) {
    const get = useThree((s) => s.get)
    const cleanup = useRef<() => void>(undefined)
    useLayoutEffect(() => () => cleanup.current?.(), [])
    function grab(e: PointerEvent) {
        if (e.button !== 0 || !e.isPrimary || cleanup.current) return
        e.preventDefault()
        e.stopPropagation()
        const node = e.currentTarget
        if (!(node instanceof HTMLElement)) return
        const plane = new Plane(new Vector3(0, 1, 0), -point.y)
        const ray = new Raycaster()
        const world = (event: PointerEvent) => {
            const { camera, gl } = get()
            const r = gl.domElement.getBoundingClientRect()
            ray.setFromCamera(
                new Vector2(
                    (2 * (event.clientX - r.left)) / r.width - 1,
                    1 - (2 * (event.clientY - r.top)) / r.height,
                ),
                camera,
            )
            return ray.ray.intersectPlane(plane, new Vector3())
        }
        const start = world(e)
        if (!start) return
        const controller = new AbortController()
        const { signal } = controller
        let last: Vector3 | undefined
        const clear = () => {
            controller.abort()
            cleanup.current = undefined
            if (node.hasPointerCapture(e.pointerId)) node.releasePointerCapture(e.pointerId)
            preview()
        }
        cleanup.current = clear
        node.setPointerCapture(e.pointerId)
        node.addEventListener(
            'pointermove',
            (event) => {
                if (event.pointerId !== e.pointerId) return
                const hit = world(event)
                if (!hit) return
                last = hit.sub(start).add(point)
                preview(last)
            },
            { signal },
        )
        node.addEventListener(
            'pointerup',
            (event) => {
                if (event.pointerId !== e.pointerId) return
                clear()
                if (last && point.distanceTo(last) > 0.02) commit(last)
            },
            { signal },
        )
        node.addEventListener('lostpointercapture', clear, { signal })
        window.addEventListener('blur', clear, { signal })
        window.addEventListener(
            'keydown',
            (event) => {
                if (event.key === 'Escape') {
                    event.preventDefault()
                    clear()
                }
            },
            { capture: true, signal },
        )
    }
    return (
        <>
            <DraftLine points={[origin, point]} color="#ffbd3f" width={2} />
            <MapLabel position={point} title={label} className="curve-handle" onGrab={grab} />
        </>
    )
}
