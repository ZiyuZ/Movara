import { createContext, useContext, useLayoutEffect, useMemo, type ReactNode } from 'react'
import { useFrame, useThree } from '@react-three/fiber'
import { Scene, type Vector3 } from 'three'
import { CSS2DObject, CSS2DRenderer } from 'three/addons/renderers/CSS2DRenderer.js'

// One DOM layer for all editor labels. No nested React roots to unmount during a backend swap.
const Labels = createContext<Scene | null>(null)
export function LabelLayer({ children }: { children: ReactNode }) {
    const canvas = useThree((s) => s.gl.domElement)
    const size = useThree((s) => s.size)
    const scene = useMemo(() => new Scene(), [])
    const renderer = useMemo(() => new CSS2DRenderer(), [])
    useLayoutEffect(() => {
        const layer = renderer.domElement
        layer.style.cssText = 'position:absolute;inset:0;pointer-events:none;overflow:hidden'
        canvas.parentElement?.appendChild(layer)
        return () => layer.remove()
    }, [canvas, renderer])
    useLayoutEffect(() => renderer.setSize(size.width, size.height), [size, renderer])
    useFrame(({ camera }) => {
        if (scene.children.length) renderer.render(scene, camera)
    })
    return <Labels.Provider value={scene}>{children}</Labels.Provider>
}

export function MapLabel({
    position,
    className,
    label,
    icon,
    onPick,
    onGrab,
    title,
}: {
    position: Vector3
    className: string
    label?: string
    icon?: string
    onGrab?: (event: PointerEvent) => void
    onPick?: () => void
    title?: string
}) {
    const scene = useContext(Labels)
    const object = useMemo(
        () => new CSS2DObject(document.createElement(onPick || onGrab ? 'button' : 'div')),
        [!!onPick, !!onGrab],
    )
    useLayoutEffect(() => {
        scene?.add(object)
        return () => {
            object.removeFromParent()
        }
    }, [scene, object])
    useLayoutEffect(() => {
        object.element.className = className
        object.element.title = title ?? ''
        object.element.style.pointerEvents = onPick || onGrab ? 'auto' : 'none'
        object.element.onpointerdown = onGrab ?? null
        object.element.onclick = onPick
            ? (e) => {
                  e.stopPropagation()
                  onPick()
              }
            : null
        const text = document.createElement('span')
        text.textContent = label ?? ''
        if (icon) {
            const image = new Image()
            image.src = icon
            image.alt = title ?? ''
            object.element.replaceChildren(image)
        } else object.element.replaceChildren(...(label ? [text] : []))
    }, [object, className, label, icon, onPick, onGrab, title])
    useLayoutEffect(() => {
        object.position.copy(position)
    })
    return null
}
