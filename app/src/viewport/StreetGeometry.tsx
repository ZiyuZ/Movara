import { useEffect, useMemo } from 'react'
import { useFrame } from '@react-three/fiber'
import type { StreetVisibility } from './streetVisibility'
import { streetTriangles, type StreetTriangles } from './streetTriangles'

export function StreetGeometry({
    source,
    views,
    pad,
}: {
    source: StreetTriangles
    views: StreetVisibility
    pad?: number
}) {
    const batch = useMemo(() => streetTriangles(source, pad), [source, pad])
    useEffect(() => () => batch.geometry.dispose(), [batch])
    useFrame(() => batch.update?.(views))
    return <primitive object={batch.geometry} attach="geometry" />
}
