import { useMemo, useRef } from 'react'
import { useFrame } from '@react-three/fiber'
import { DoubleSide, Color, InstancedMesh, Object3D, Vector3 } from 'three'
import type { SignalColor } from '@/generated'
import { useSignals, pick, phase } from './signals'
import { useUI } from '@/store/uiStore'
import { frameBuffer } from '@/store/frameBuffer'

import type { MapProps } from './RoadNetworkMesh'

const colors = {
    Green: new Color(0.01, 2.65, 0.24),
    Red: new Color(6, 0.04, 0.01),
    Yellow: new Color(4, 2, 0.015),
}
const bulbs: SignalColor[] = ['Red', 'Yellow', 'Green']
const off = new Color('#24303b')
export function TrafficSignals({ view, center }: MapProps) {
    const lenses = useRef<InstancedMesh>(null)
    const dots = useRef<InstancedMesh>(null)
    const { fixtures } = useSignals({ view, center })
    const scratch = useMemo(() => ({ part: new Object3D(), forward: new Vector3() }), [])
    useFrame(({ camera }) => {
        const lights = lenses.current,
            markers = dots.current
        if (!lights || !markers) return
        const { part, forward } = scratch
        const mode = useUI.getState().mode
        const snap =
            mode === 'simulate' || mode === 'drive' ? frameBuffer.latest()?.snapshot : undefined
        const overhead = camera.getWorldDirection(forward).y < -0.56
        let k = 0
        fixtures.forEach(({ s, p, id, height }, i) => {
            const color = phase(s, id, snap)
            if (s.dynamic)
                for (const [index, name] of bulbs.entries()) {
                    part.position.copy(p)
                    part.position.x -= 0.155 * Math.cos(s.heading)
                    part.position.z += 0.155 * Math.sin(s.heading)
                    part.position.y += height + 0.34 * (1 - index)
                    part.scale.setScalar(0.135)
                    part.updateMatrix()
                    lights.setMatrixAt(k, part.matrix)
                    lights.setColorAt(k++, name === color ? colors[name] : off)
                }
            part.position.copy(p)
            part.position.y += height + 0.72
            part.scale.setScalar(overhead && color ? 0.46 : 0)
            part.updateMatrix()
            markers.setMatrixAt(i, part.matrix)
            markers.setColorAt(i, color ? colors[color] : off)
        })
        lights.count = k
        for (const m of [lights, markers]) {
            m.instanceMatrix.needsUpdate = true
            if (m.instanceColor) m.instanceColor.needsUpdate = true
            m.boundingSphere = null
        }
    })
    const dynamic = fixtures.filter((f) => f.s.dynamic)
    return (
        <>
            {fixtures.map(({ s, p, id, height }, i) => (
                <group key={i} position={p} rotation-y={s.heading} onClick={(e) => pick(e, id)}>
                    <mesh castShadow position-y={height / 2}>
                        <cylinderGeometry args={[0.07, 0.092, height, 8]} />
                        <meshStandardMaterial color="#55626a" />
                    </mesh>
                    {s.dynamic ? (
                        <mesh castShadow position-y={height}>
                            <boxGeometry args={[0.34, 1.17, 0.49]} />
                            <meshStandardMaterial color="#1e2630" />
                        </mesh>
                    ) : (
                        <mesh
                            position-y={height - 0.65}
                            rotation={[
                                0,
                                -Math.PI / 2,
                                s.sign?.kind === 'yield' ? Math.PI : Math.PI / 8,
                            ]}
                        >
                            <circleGeometry args={[0.49, s.sign?.kind === 'yield' ? 3 : 8]} />
                            <meshStandardMaterial
                                side={DoubleSide}
                                color={s.sign?.kind === 'flashing_yellow' ? '#ffc555' : '#e94b35'}
                            />
                        </mesh>
                    )}
                </group>
            ))}
            <instancedMesh
                name="signals"
                ref={lenses}
                args={[undefined, undefined, dynamic.length * 3]}
                onClick={(e) => {
                    if (e.instanceId !== undefined)
                        pick(e, dynamic[Math.floor(e.instanceId / 3)].id)
                }}
            >
                <sphereGeometry args={[1, 12, 8]} />
                <meshBasicMaterial toneMapped={false} />
            </instancedMesh>
            <instancedMesh
                name="aerialSignals"
                ref={dots}
                args={[undefined, undefined, fixtures.length]}
                onClick={(e) => {
                    if (e.instanceId !== undefined) pick(e, fixtures[e.instanceId].id)
                }}
            >
                <sphereGeometry args={[1, 12, 8]} />
                <meshBasicMaterial toneMapped={false} />
            </instancedMesh>
        </>
    )
}
