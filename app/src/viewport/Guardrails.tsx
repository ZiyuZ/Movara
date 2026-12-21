import { useLayoutEffect, useMemo, useRef } from 'react'
import { InstancedMesh, Matrix4, Object3D, Vector3 } from 'three'
import { toThree } from '@/lib/coords'
import type { MapProps } from './RoadNetworkMesh'

function Batch({
    matrices,
    color,
    flat = false,
    reflective = false,
}: {
    matrices: Matrix4[]
    color: string
    flat?: boolean
    reflective?: boolean
}) {
    const ref = useRef<InstancedMesh>(null)
    useLayoutEffect(() => {
        const mesh = ref.current
        if (!mesh) return
        matrices.forEach((m, i) => mesh.setMatrixAt(i, m))
        mesh.instanceMatrix.needsUpdate = true
        mesh.computeBoundingSphere()
    }, [matrices])
    if (!matrices.length) return null
    return (
        <instancedMesh
            ref={ref}
            args={[undefined, undefined, matrices.length]}
            castShadow={!flat}
            receiveShadow={!flat}
        >
            <boxGeometry />
            {flat ? (
                <meshBasicMaterial color={color} />
            ) : (
                <meshStandardMaterial
                    color={color}
                    metalness={0.13}
                    roughness={0.46}
                    emissive={reflective ? color : '#000000'}
                    emissiveIntensity={0.35}
                />
            )}
        </instancedMesh>
    )
}

export function Guardrails({ view, center, flat = false }: MapProps & { flat?: boolean }) {
    const { steel, bases, tape } = useMemo(() => {
        const steel: Matrix4[] = [],
            bases: Matrix4[] = [],
            tape: Matrix4[] = []
        const box = new Object3D(),
            axis = new Vector3(1, 0, 0)
        function add(target: Matrix4[], y: number, w: number, h: number, d: number) {
            box.position.y += y
            box.scale.set(w, h, d)
            box.updateMatrix()
            target.push(box.matrix.clone())
            box.position.y -= y
        }
        for (const run of view.guardrails) {
            const top = run.kind === 'Median' ? 1.12 : 0.88
            const line = run.points.map((p) => toThree(p).sub(center))
            const total = line.reduce((s, p, i) => (i ? s + p.distanceTo(line[i - 1]) : 0), 0)
            if (total < 0.001) continue
            // Keep post and picket spacing continuous across samples and curves.
            const spans = Math.max(1, Math.round(total / 3))
            const steps = Math.max(1, Math.round(total / spans / 0.2))
            const count = spans * steps
            let station = 0,
                k = 0
            for (let i = 1; i < line.length; i++) {
                const start = line[i - 1],
                    end = line[i],
                    len = start.distanceTo(end)
                if (!len) continue
                box.quaternion.setFromUnitVectors(axis, end.clone().sub(start).normalize())
                box.position.lerpVectors(start, end, 0.5)
                if (flat) {
                    add(steel, 0.12, len + 0.01, 0.05, 0.16)
                    continue
                }
                for (const y of [0.23, top - 0.095]) add(steel, y, len + 0.008, 0.054, 0.05)
                box.rotation.set(0, Math.atan2(start.z - end.z, end.x - start.x), 0)
                while (k <= count && (total * k) / count <= station + len + 1e-6) {
                    box.position.lerpVectors(start, end, ((total * k) / count - station) / len)
                    if (k % steps === 0) {
                        add(bases, 0.07, 0.36, 0.14, 0.3)
                        add(steel, top / 2, 0.1, top, 0.1)
                        add(steel, top - 0.018, 0.123, 0.036, 0.123)
                        add(tape, top - 0.19, 0.104, 0.105, 0.104)
                    } else {
                        add(steel, (top + 0.135) / 2, 0.025, top - 0.325, 0.025)
                    }
                    k++
                }
                station += len
            }
        }
        return { steel, bases, tape }
    }, [view, center, flat])
    return (
        <>
            <Batch matrices={steel} color={flat ? '#223346' : '#edf1f4'} flat={flat} />
            <Batch matrices={bases} color="#282e35" />
            <Batch matrices={tape} color="#f2c22e" reflective />
        </>
    )
}
