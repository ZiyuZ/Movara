import type { Scans } from './streetAssets'
import { MeshStandardNodeMaterial } from 'three/webgpu'
import { siteTexture, twilight, type SitePlan } from './streetscape'
import { Crossings } from './Crossings'
import { groundNodes } from './terrain'
import { frameBuffer } from '@/store/frameBuffer'
import { useTheme } from '@/store/theme'
import { useCamera } from '@/store/camera'
import { streetTextures } from './textures'
import { useRef, useEffect, useMemo } from 'react'
import { extend, useFrame } from '@react-three/fiber'
import { DoubleSide, type Vector3, Color, MathUtils } from 'three'
import type { NetworkView } from '@/generated'
import type { surfaces } from './surfaces'

export type MapProps = { view: NetworkView; center: Vector3 }
export type Layers = { layers: ReturnType<typeof surfaces> }
const Standard = extend(MeshStandardNodeMaterial)
const landscape = new Color('#798b80'),
    map = new Color('#1d262e'),
    day = new Color('#a5b69d'),
    paper = new Color('#edf1f3')
export function RoadNetworkMesh({
    view,
    center,
    layers,
    site,
    scans,
}: MapProps & Layers & { site?: SitePlan; scans?: Scans }) {
    const land = useMemo(() => (site ? siteTexture(site) : undefined), [site])
    useEffect(
        () => () => {
            land?.map?.dispose()
            land?.illumination.dispose()
        },
        [land],
    )
    const { lawn, stone } = useMemo(streetTextures, [])
    useEffect(
        () => () => {
            lawn.dispose()
            stone.dispose()
        },
        [lawn, stone],
    )
    const dark = useTheme((s) => s.theme === 'dark')
    const pavement = useRef<MeshStandardNodeMaterial>(null)
    const {
        radiance,
        darkness,
        lawnLight,
        lawnNormal,
        lawnRough,
        paint,
        paintLight,
        wet,
        water,
        frost,
        terrain: grass,
        road,
    } = useMemo(() => groundNodes(stone, lawn, land, scans), [stone, lawn, land, scans])
    const terrain = useRef<MeshStandardNodeMaterial>(null)
    useFrame(({ camera }) => {
        if (!useCamera.getState().street) return
        const env = frameBuffer.latest()?.snapshot.environment
        darkness.value = twilight(env?.sun_elevation_deg ?? 56)
        wet.value = env?.road_wetness ?? 0
        water.value = env?.puddle_cover ?? 0
        frost.value = env?.snow_cover ?? 0
        if (pavement.current)
            pavement.current.envMapIntensity = 0.36 + wet.value * 1.38 + water.value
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
            {/* Shorter triangles preserve depth precision at grazing angles near the hood. */}
            <mesh
                renderOrder={-1}
                rotation={[-Math.PI / 2, 0, 0]}
                position-y={view.bounds_min.z - center.y - 0.06}
                receiveShadow
            >
                <planeGeometry args={[12000, 12000, 64, 64]} />
                <Standard
                    key={(land?.illumination.uuid ?? '') + scans?.grass.diffuse.uuid}
                    normalNode={lawnNormal}
                    roughnessNode={lawnRough}
                    ref={terrain}
                    colorNode={grass}
                    emissiveNode={lawnLight}
                    roughness={1}
                    polygonOffset
                    polygonOffsetUnits={4}
                />
            </mesh>
            {layers.map(({ positions, colors, widths, paving }, i) => (
                <mesh key={i} receiveShadow renderOrder={i}>
                    <bufferGeometry onUpdate={(g) => g.computeVertexNormals()}>
                        <bufferAttribute attach="attributes-position" args={[positions, 3]} />
                        <bufferAttribute attach="attributes-color" args={[colors, 3]} />
                        {i === 0 && (
                            <bufferAttribute attach="attributes-paving" args={[paving, 3]} />
                        )}
                        {i === 0 && <bufferAttribute attach="attributes-lane" args={[widths, 2]} />}
                    </bufferGeometry>
                    {i === 0 ? (
                        <Standard
                            key={(land?.illumination.uuid ?? '') + scans?.asphalt.diffuse.uuid}
                            ref={pavement}
                            {...road}
                            side={DoubleSide}
                        />
                    ) : (
                        <Standard
                            key={land?.illumination.uuid}
                            emissiveNode={paintLight}
                            colorNode={paint}
                            roughness={0.95}
                            side={DoubleSide}
                            polygonOffset
                            polygonOffsetFactor={-2}
                            polygonOffsetUnits={-3}
                        />
                    )}
                </mesh>
            ))}
            <Crossings
                key={land?.illumination.uuid}
                view={view}
                center={center}
                street
                radiance={radiance}
                darkness={darkness}
            />
        </>
    )
}
