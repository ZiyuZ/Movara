import { useLayoutEffect, useMemo } from 'react'
import {
    BufferAttribute,
    BufferGeometry,
    DynamicDrawUsage,
    Line,
    LineBasicMaterial,
    type Vector3,
} from 'three'

type Props = { points: Vector3[]; width: number; color: string }

// A straight preview can become an arc during the same drag. Reserve space
// for both the arc and the ring before the first pointer update.
export function DraftLine({ points, width, color }: Props) {
    const capacity = Math.max(128, 2 ** Math.ceil(Math.log2(points.length)))
    const line = useMemo(() => {
        const geometry = new BufferGeometry()
        const positions = new BufferAttribute(new Float32Array(capacity * 3), 3).setUsage(
            DynamicDrawUsage,
        )
        geometry.setAttribute('position', positions)
        const material = new LineBasicMaterial({
            color,
            linewidth: width,
            transparent: true,
            depthTest: false,
            depthWrite: false,
        })
        const stroke = new Line(geometry, material)
        stroke.name = 'road-draft'
        stroke.renderOrder = 80
        stroke.frustumCulled = false
        return stroke
    }, [capacity, width, color])
    useLayoutEffect(() => {
        const attr = line.geometry.getAttribute('position')
        for (let i = 0; i < points.length; i++) {
            const p = points[i]
            attr.setXYZ(i, p.x, p.y, p.z)
        }
        line.geometry.setDrawRange(0, points.length)
        attr.needsUpdate = true
    }, [line, points])
    useLayoutEffect(
        () => () => {
            line.geometry.dispose()
            line.material.dispose()
        },
        [line],
    )
    return <primitive object={line} />
}
