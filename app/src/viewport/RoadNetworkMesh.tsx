import { groundPlane, type SceneGround } from './sceneGround'
import type { WetLights } from './wetLights'
import { sampleForRender } from './pose'
import type { Scans } from './streetAssets'
import { MeshStandardNodeMaterial } from 'three/webgpu'
import { siteTexture, twilight, type SitePlan } from './streetscape'
import { Crossings } from './Crossings'
import { groundNodes } from './terrain'
import { sky } from './weather'
import { useTheme } from '@/store/theme'
import { useCamera } from '@/store/camera'
import { patina, streetTextures } from './textures'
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
    ground,
    scans,
    reflections,
}: MapProps & Layers & { ground?: SceneGround; site?: SitePlan; scans?: Scans; reflections?: WetLights }) {
    const plane = useMemo(() => groundPlane(center, ground), [center, ground])
    const daylight = useMemo(() => (ground?.tint ? new Color(ground.tint) : day), [ground?.tint])
    useEffect(() => () => plane.dispose(), [plane])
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
    const wearMap = useMemo(() => (scans ? patina() : undefined), [scans])
    useEffect(() => () => wearMap?.dispose(), [wearMap])
    const dark = useTheme((s) => s.theme === 'dark')
    const {
        radiance,
        darkness,
        lawnLight,
        lawnNormal,
        lawnRough,
        paint,
        paintLight,
        wet,
        rain,
        seconds,
        water,
        frost,
        terrain: grass,
        road,
    } = useMemo(
        () => groundNodes(stone, lawn, land, scans, wearMap, reflections),
        [stone, lawn, land, scans, wearMap, reflections],
    )
    const terrain = useRef<MeshStandardNodeMaterial>(null)
    useFrame(({ camera, clock }) => {
        if (!useCamera.getState().street) return
        const env = sky
        darkness.value = twilight(env?.sun_elevation_deg ?? 56)
        const frame = sampleForRender()
        seconds.value = frame?.time ?? clock.elapsedTime
        rain.value = env.rain
        wet.value = env?.road_wetness ?? 0
        water.value = env?.puddle_cover ?? 0
        frost.value = env?.snow_cover ?? 0
        terrain.current?.color.lerpColors(
            dark ? landscape : daylight,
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
                geometry={plane}
                position-y={(ground?.level ?? view.bounds_min.z) - center.y - 0.06}
                receiveShadow
            >
                <Standard
                    key={(land?.illumination.uuid ?? '') + scans?.grass.uuid}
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
                            key={
                                (land?.illumination.uuid ?? '') +
                                scans?.asphalt.uuid +
                                Boolean(reflections)
                            }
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
