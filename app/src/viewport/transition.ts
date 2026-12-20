import { addAfterEffect, useThree } from '@react-three/fiber'
import { useRef, useLayoutEffect } from 'react'
import { useCamera } from '@/store/camera'

// Capture the last outgoing frame before the drawing buffer is discarded. Wait for
// the first rendered frame of the replacement, including a cold street chunk load.
export function useLevelTransition() {
    const canvas = useThree((s) => s.gl.domElement)
    const pending = useRef<boolean | undefined>(undefined)
    const presented = useRef(false)
    useLayoutEffect(() => {
        let overlay: HTMLCanvasElement | undefined
        let fade: Animation | undefined
        const remove = () => {
            fade?.cancel()
            overlay?.remove()
            overlay = undefined
            fade = undefined
        }
        const off = addAfterEffect(() => {
            const street = pending.current
            if (street === undefined) {
                if (overlay && !fade && presented.current === useCamera.getState().street) {
                    fade = overlay.animate([{ opacity: 1 }, { opacity: 0 }], {
                        duration: 600,
                        easing: 'ease-in-out',
                        fill: 'forwards',
                    })
                    fade.onfinish = remove
                }
                return
            }
            pending.current = undefined
            remove()
            if (!matchMedia('(prefers-reduced-motion: reduce)').matches) {
                const layer = document.createElement('canvas')
                layer.width = canvas.width
                layer.height = canvas.height
                const ctx = layer.getContext('2d')
                if (ctx && canvas.parentElement) {
                    ctx.drawImage(canvas, 0, 0)
                    layer.style.cssText =
                        'position:absolute;inset:0;width:100%;height:100%;pointer-events:none'
                    canvas.parentElement.appendChild(layer)
                    overlay = layer
                }
            }
            useCamera.setState({ street })
        })
        const unsubscribe = useCamera.subscribe(() => {
            pending.current = undefined
        })
        return () => {
            off()
            unsubscribe()
            remove()
        }
    }, [canvas])
    return { pending, presented }
}
