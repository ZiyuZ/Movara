import { Line } from '@react-three/drei/core/Line.js'
import { Html } from '@react-three/drei/web/Html.js'
import { useMemo } from 'react'
import { Color, type Vector3 } from 'three'
import { toThree } from '@/lib/coords'
import type { Vec3 } from '@/generated'
export function Preview({ points, center }: { points: Vec3[]; center: Vector3 }) {
    const line = useMemo(() => points.map((p) => toThree(p).sub(center)), [center, points])
    const colors = useMemo(
        () =>
            line.map((_, i) =>
                new Color('#11dda1').lerp(new Color('#409aff'), i / (line.length - 1)),
            ),
        [line],
    )
    if (line.length < 2) return null
    return (
        <>
            <Line
                points={line}
                color="#112b49"
                lineWidth={7}
                depthTest={false}
                transparent
                renderOrder={90}
            />
            <Line
                points={line}
                vertexColors={colors}
                lineWidth={4}
                depthTest={false}
                transparent
                renderOrder={91}
            />
            {[0, line.length - 1].map((i) => (
                <Html key={i} position={line[i]} center pointerEvents="none" zIndexRange={[1, 1]}>
                    <div
                        className="rounded-full border border-white text-white font-mono font-bold px-1.5"
                        style={{ background: i ? '#125fcb' : '#05765e' }}
                    >
                        {i ? 'B' : 'A'}
                    </div>
                </Html>
            ))}
        </>
    )
}
