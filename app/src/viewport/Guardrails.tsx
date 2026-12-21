import { useLayoutEffect, useMemo, useRef } from 'react'
import { InstancedMesh, Matrix4, Object3D, Vector3 } from 'three'
import { toThree } from '@/lib/coords'
import type { MapProps } from './RoadNetworkMesh'

export function Guardrails({ view, center, flat = false }: MapProps & { flat?: boolean }) {
    const ref = useRef<InstancedMesh>(null)
    const matrices = useMemo(() => {
        const parts: Matrix4[] = []
        const box = new Object3D(),
            axis = new Vector3(1, 0, 0)
        for (const line of view.guardrails) {
            let nextPost = 0
            for (let i = 1; i < line.length; i++) {
                const start = toThree(line[i - 1]).sub(center),
                    end = toThree(line[i]).sub(center)
                const length = start.distanceTo(end)
                if (length < 0.001) continue
                box.quaternion.setFromUnitVectors(axis, end.clone().sub(start).normalize())
                for (const height of flat ? [0.12] : [0.42, 0.88]) {
                    box.position.lerpVectors(start, end, 0.5)
                    box.position.y += height
                    box.scale.set(length + 0.01, 0.068, flat ? 0.18 : 0.075)
                    box.updateMatrix()
                    parts.push(box.matrix.clone())
                }
                if (flat) continue
                box.quaternion.identity()
                box.scale.set(0.1, 0.94, 0.1)
                while (nextPost <= length) {
                    box.position.lerpVectors(start, end, nextPost / length)
                    box.position.y += 0.47
                    box.updateMatrix()
                    parts.push(box.matrix.clone())
                    nextPost += 2.4
                }
                nextPost -= length
                if (i === line.length - 1 && nextPost < 2.1) {
                    box.position.copy(end)
                    box.position.y += 0.47
                    box.updateMatrix()
                    parts.push(box.matrix.clone())
                }
            }
        }
        return parts
    }, [view, center, flat])
    useLayoutEffect(() => {
        const mesh = ref.current
        if (!mesh) return
        matrices.forEach((m, i) => mesh.setMatrixAt(i, m))
        mesh.instanceMatrix.needsUpdate = true
        mesh.computeBoundingSphere()
    }, [matrices])
    return matrices.length ? (
        <instancedMesh
            ref={ref}
            args={[undefined, undefined, matrices.length]}
            castShadow={!flat}
            receiveShadow={!flat}
        >
            <boxGeometry />
            {flat ? (
                <meshBasicMaterial color="#223346" />
            ) : (
                <meshStandardMaterial color="#c3ced6" metalness={0.54} roughness={0.43} />
            )}
        </instancedMesh>
    ) : null
}
