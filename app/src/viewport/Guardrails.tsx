import { useLayoutEffect, useMemo, useRef } from 'react'
import { useFrame } from '@react-three/fiber'
import { DoubleSide, InstancedMesh, Vector3 } from 'three'
import type { MapProps } from './RoadNetworkMesh'
import { drawRails, railSpans } from './guardrailGeometry'
import { concreteBarriers } from './concreteBarriers'
import { StreetGeometry } from './StreetGeometry'
import type { StreetVisibility } from './streetVisibility'

type Props = MapProps & { flat?: boolean; views?: StreetVisibility }

export function Guardrails({ view, center, flat = false, views }: Props) {
    const concrete = useMemo(
        () => concreteBarriers(view.guardrails, center, flat),
        [view, center, flat],
    )
    return (
        <>
            <MetalRails view={view} center={center} flat={flat} views={views} />
            {concrete && (
                <mesh name="Concrete barriers" castShadow={!flat} receiveShadow={!flat}>
                    {views ? <StreetGeometry source={concrete} views={views} pad={32} /> : <bufferGeometry>
                        <bufferAttribute
                            attach="attributes-position"
                            args={[concrete.positions, 3]}
                        />
                        <bufferAttribute attach="attributes-color" args={[concrete.colors, 3]} />
                        <bufferAttribute attach="index" args={[concrete.indices, 1]} />
                    </bufferGeometry>}
                    {flat ? (
                        <meshBasicMaterial color="#34475b" side={DoubleSide} />
                    ) : (
                        <meshStandardMaterial
                            vertexColors
                            flatShading
                            side={DoubleSide}
                            roughness={0.86}
                        />
                    )}
                </mesh>
            )}
        </>
    )
}

function MetalRails({ view, center, flat = false, views }: Props) {
    const data = useMemo(() => railSpans(view.guardrails, center), [view, center])
    const steel = useRef<InstancedMesh>(null),
        base = useRef<InstancedMesh>(null),
        tape = useRef<InstancedMesh>(null)
    const last = useMemo(() => new Vector3(Infinity, 0, 0), [data])
    const forward = useMemo(() => new Vector3(), [])
    const before = useMemo(() => new Vector3(), [])
    const reflected = useRef(false)
    function update(eye?: Vector3) {
        if (!steel.current) return
        const meshes = { steel: steel.current, base: base.current, tape: tape.current }
        for (const mesh of Object.values(meshes)) if (mesh) mesh.count = 0
        drawRails(data.spans, eye, (key, m) => {
            const target = meshes[key]!
            target.setMatrixAt(target.count++, m)
        }, views)
        for (const mesh of Object.values(meshes)) {
            if (!mesh || !mesh.count) continue
            const attr = mesh.instanceMatrix
            attr.clearUpdateRanges()
            attr.addUpdateRange(0, mesh.count * 16)
            attr.needsUpdate = true
        }
    }
    useLayoutEffect(() => {
        if (flat) update()
        last.x = Infinity
    }, [data, flat, last])
    useFrame(({ camera }) => {
        if (flat || !data.spans.length) return
        camera.getWorldDirection(forward)
        if (last.distanceToSquared(camera.position) < 36 && before.dot(forward) > 0.999 &&
            reflected.current === !!views?.rearActive) return
        reflected.current = !!views?.rearActive
        before.copy(forward)
        last.copy(camera.position)
        update(last)
    })
    if (!data.spans.length) return null
    if (flat)
        return (
            <instancedMesh
                ref={steel}
                name="Guardrails"
                args={[undefined, undefined, data.spans.length]}
                frustumCulled={false}
            >
                <boxGeometry />
                <meshBasicMaterial color="#223346" />
            </instancedMesh>
        )
    return (
        <>
            <instancedMesh
                ref={steel}
                name="Guardrails"
                args={[undefined, undefined, data.steel]}
                castShadow
                receiveShadow
                frustumCulled={false}
            >
                <boxGeometry />
                <meshStandardMaterial color="#edf1f4" metalness={0.13} roughness={0.46} />
            </instancedMesh>
            <instancedMesh
                ref={base}
                name="Feet"
                args={[undefined, undefined, data.posts]}
                castShadow
                receiveShadow
                frustumCulled={false}
            >
                <boxGeometry />
                <meshStandardMaterial color="#282e35" metalness={0.13} roughness={0.46} />
            </instancedMesh>
            <instancedMesh
                ref={tape}
                name="Reflectors"
                args={[undefined, undefined, data.posts]}
                castShadow
                receiveShadow
                frustumCulled={false}
            >
                <boxGeometry />
                <meshStandardMaterial
                    color="#f2c22e"
                    metalness={0.13}
                    roughness={0.46}
                    emissive="#f2c22e"
                    emissiveIntensity={0.35}
                />
            </instancedMesh>
        </>
    )
}
