import { useTheme } from '@/store/theme'
import { useCamera } from '@/store/camera'
import { useRef } from 'react'
import { useFrame } from '@react-three/fiber'
import { DoubleSide, type Vector3, type MeshStandardMaterial, Color, MathUtils } from 'three'
import type { NetworkView } from '@/generated'
import type { surfaces } from './surfaces'

export type MapProps = { view: NetworkView; center: Vector3 }
export type Layers = { layers: ReturnType<typeof surfaces> }
const landscape = new Color('#798b80'),
    map = new Color('#1d262e'),
    day = new Color('#a5b69d'),
    paper = new Color('#edf1f3')
export function RoadNetworkMesh({ view, center, layers }: MapProps & Layers) {
    const dark = useTheme((s) => s.theme === 'dark')
    const terrain = useRef<MeshStandardMaterial>(null)
    useFrame(({ camera }) => {
        terrain.current?.color.lerpColors(
            dark ? landscape : day,
            dark ? map : paper,
            useCamera.getState().projection === '3d'
                ? 0
                : MathUtils.smoothstep(camera.position.y, 145, 280),
        )
    })
    return (
        <>
            {/* The landscape is a backdrop. It never competes with the road in the depth buffer. */}
            <mesh
                renderOrder={-1}
                rotation={[-Math.PI / 2, 0, 0]}
                position-y={view.bounds_min.z - center.y - 0.24}
                receiveShadow
            >
                <planeGeometry args={[12000, 12000]} />
                <meshStandardMaterial ref={terrain} roughness={1} depthWrite={false} />
            </mesh>
            {layers.map(({ positions, colors }, i) => (
                <mesh key={i} receiveShadow renderOrder={i}>
                    <bufferGeometry onUpdate={(g) => g.computeVertexNormals()}>
                        <bufferAttribute attach="attributes-position" args={[positions, 3]} />
                        <bufferAttribute attach="attributes-color" args={[colors, 3]} />
                    </bufferGeometry>
                    <meshStandardMaterial
                        vertexColors
                        roughness={i ? 0.68 : 0.94}
                        side={DoubleSide}
                        polygonOffset={!!i}
                        polygonOffsetFactor={-2}
                        polygonOffsetUnits={-3}
                    />
                </mesh>
            ))}
        </>
    )
}
