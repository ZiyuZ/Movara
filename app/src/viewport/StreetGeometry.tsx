import { useCallback, useEffect, useMemo } from 'react'
import type { Mesh } from 'three'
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
    const attach = useCallback((mesh: Mesh) => {
        const old = mesh.geometry
        mesh.geometry = batch.geometry
        const detach = batch.bind?.(mesh)
        return () => {
            detach?.()
            mesh.geometry = old
        }
    }, [batch])
    useEffect(() => () => batch.geometry.dispose(), [batch])
    useFrame(() => batch.update?.(views))
    return <primitive object={batch.geometry} attach={attach} />
}
