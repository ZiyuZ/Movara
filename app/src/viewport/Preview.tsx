import { Line2 } from 'three/addons/lines/webgpu/Line2.js'
import { LineGeometry } from 'three/addons/lines/LineGeometry.js'
import { Line2NodeMaterial } from 'three/webgpu'
import { MapLabel } from './Labels'
import { useLayoutEffect, useMemo } from 'react'
import { Color, type Vector3 } from 'three'
import { toThree } from '@/lib/coords'
import type { Vec3 } from '@/generated'
export function Preview({ points, center }: { points: Vec3[]; center: Vector3 }) {
    const line = useMemo(() => points.map((p) => toThree(p).sub(center)), [center, points])
    const colors = useMemo(
        () =>
            line.map((_, i) =>
                new Color('#11dda1').lerp(new Color('#409aff'), i / Math.max(1, line.length - 1)),
            ),
        [line],
    )
    const strokes = useMemo(() => {
        if (line.length < 2) return []
        const geometry = new LineGeometry().setPositions(line.flatMap((p) => p.toArray()))
        geometry.setColors(colors.flatMap((c) => c.toArray()))
        return [7, 4].map((linewidth, i) => {
            const material = new Line2NodeMaterial({
                linewidth,
                vertexColors: i === 1,
                color: i ? 'white' : '#112b49',
                transparent: true,
                depthTest: false,
                depthWrite: false,
            })
            return new Line2(geometry, material)
        })
    }, [colors, line])
    useLayoutEffect(
        () => () => {
            strokes[0]?.geometry.dispose()
            strokes.forEach((s) => s.material.dispose())
        },
        [strokes],
    )
    if (line.length < 2) return null
    const startBelow = line[0].z > line[line.length - 1].z
    return (
        <>
            {strokes.map((object, i) => (
                <primitive key={i} object={object} renderOrder={90 + i} />
            ))}
            {[0, line.length - 1].map((i) => (
                <MapLabel
                    key={i}
                    position={line[i]}
                    label={i ? 'B' : 'A'}
                    className={
                        'rounded-full border border-white text-white font-mono font-bold px-1.5 ' +
                        (i ? 'bg-[#125fcb]' : 'bg-[#05765e]') +
                        ((i === 0) === startBelow ? ' translate-y-3' : ' -translate-y-3')
                    }
                />
            ))}
        </>
    )
}
