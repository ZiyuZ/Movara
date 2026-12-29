import { useLayoutEffect, useRef } from 'react'
import { CanvasTexture, type MeshBasicMaterial, type Vector3 } from 'three'
import type { NetworkView, PavementMark } from '@/generated'
import { toThree } from '@/lib/coords'
function Lettering({ mark, center }: { mark: PavementMark; center: Vector3 }) {
    const ref = useRef<MeshBasicMaterial>(null)
    const text = mark.kind === 'stop_text' ? 'STOP' : mark.name
    useLayoutEffect(() => {
        const c = document.createElement('canvas')
        c.width = 512
        c.height = 384
        const ctx = c.getContext('2d')!
        ctx.fillStyle = '#fff'
        ctx.font = 'bold 300px "Inter Variable","Noto Sans SC",sans-serif'
        ctx.textAlign = 'center'
        const box = ctx.measureText(text)
        // A one-character road stencil has explicit dimensions. Fill the
        // painted rectangle even when the fallback CJK font is square.
        const width = box.actualBoundingBoxLeft + box.actualBoundingBoxRight
        const height = box.actualBoundingBoxAscent + box.actualBoundingBoxDescent
        if (/^\p{Script=Han}$/u.test(text) && width > 0 && height > 0) {
            ctx.translate(c.width / 2, c.height / 2)
            ctx.scale((c.width * 0.92) / width, (c.height * 0.94) / height)
            ctx.fillText(
                text,
                (box.actualBoundingBoxLeft - box.actualBoundingBoxRight) / 2,
                (box.actualBoundingBoxAscent - box.actualBoundingBoxDescent) / 2,
            )
        } else {
            ctx.fillText(
                text,
                256,
                192 + (box.actualBoundingBoxAscent - box.actualBoundingBoxDescent) / 2,
                508,
            )
        }
        const tex = new CanvasTexture(c)
        tex.anisotropy = 8
        ref.current!.map = tex
        ref.current!.needsUpdate = true
        return () => tex.dispose()
    }, [text])
    return (
        <group position={toThree(mark.center).sub(center)} rotation-y={mark.heading - Math.PI / 2}>
            <mesh
                rotation-x={-Math.PI / 2 + Math.atan(mark.grade)}
                position-y={0.006}
                renderOrder={4}
            >
                <planeGeometry args={[mark.width, mark.length]} />
                <meshBasicMaterial
                    ref={ref}
                    color="#dadfe4"
                    alphaTest={0.3}
                    polygonOffset
                    polygonOffsetFactor={-3}
                    polygonOffsetUnits={-3}
                />
            </mesh>
        </group>
    )
}
export function RoadText({ view, center }: { view: NetworkView; center: Vector3 }) {
    return view.pavement_marks.map((m, i) =>
        m.kind === 'stop_text' ||
        (m.kind === 'other_stencil' && m.name && !m.name.startsWith('Stencil_')) ? (
            <Lettering key={i} mark={m} center={center} />
        ) : null,
    )
}
