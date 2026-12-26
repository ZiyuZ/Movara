import { wetLights } from './wetLights'
import { Bridges } from './Bridges'
import { RoadDetails } from './RoadDetails'
import { useStreetAssets } from './streetAssets'
import { CityEnvironment, Trees } from './CityEnvironment'
import { usePreferences } from '@/store/preferences'
import { usePreparation } from '@/store/loading'
import { useLayoutEffect, useCallback, useState, useMemo } from 'react'
import { useFrame, useThree } from '@react-three/fiber'
import { Mesh, MeshStandardMaterial, type PerspectiveCamera } from 'three'
import { sky, useStreetWeather } from './weather'
import { twilight } from './streetscape'
import { RoadNetworkMesh, type MapProps, type Layers } from './RoadNetworkMesh'
import { TrafficSignals } from './TrafficSignals'
import { DynamicActors } from './DynamicActors'
import { SceneAtmosphere } from './SceneAtmosphere'
import { Guardrails } from './Guardrails'
import { useScenery } from './useScenery'

export default function Street3DLayer({
    view,
    center,
    layers,
    active,
    camera,
    amount,
    onReady,
    projectName,
}: MapProps &
    Layers & {
        active: boolean
        camera: PerspectiveCamera
        amount: React.RefObject<number>
        onReady: () => void
        projectName?: string
    }) {
    const [stage, setStage] = useState(0)
    useStreetWeather(active || stage === 6)
    const gl = useThree((s) => s.gl)
    const quality = usePreferences((s) => s.lighting)
    const detailed = quality !== 'performance'
    const full = quality === 'high' || quality === 'ultra'
    const reflections = useMemo(() => (full ? wetLights() : undefined), [full])
    const scenery = useScenery({ view, center, layers }, projectName, full)
    // Only materials explicitly labelled by a scene author follow the window switch.
    const windows = useMemo(() => {
        const lights = new Map<MeshStandardMaterial, number>()
        scenery?.model?.traverse((node) => {
            if (!(node instanceof Mesh)) return
            for (const m of [node.material].flat()) {
                if (
                    m instanceof MeshStandardMaterial &&
                    (m.name.startsWith('Windows ') || m.name === 'StreetLamp')
                )
                    lights.set(m, m.emissiveIntensity)
            }
        })
        return lights
    }, [scenery?.model])
    useFrame(() => {
        if (!active || !windows.size) return
        const mode = usePreferences.getState().windows
        const sun = sky.sun_elevation_deg ?? 42
        const factor = mode === 'auto' ? twilight(sun) : Number(mode === 'on')
        for (const [m, intensity] of windows) {
            const lamp = m.name === 'Windows Lamp' || m.name === 'StreetLamp'
            m.emissiveIntensity = (lamp ? twilight(sun) : factor) * intensity
        }
    })
    const { scans, skies, trees, kit, settled } = useStreetAssets(
        detailed,
        !!scenery?.anchors?.trees || (detailed && !!scenery?.layout),
        full,
    )

    const compiled = useCallback(() => {
        setStage(7)
        onReady()
    }, [onReady])
    const preparing = stage === 6
    useLayoutEffect(() => {
        if (!scenery || stage >= 6) return
        if (stage === 0)
            usePreparation.setState({ phase: 'Loading materials and trees', progress: 39 })
        if (!settled) return
        usePreparation.setState({ phase: 'Compiling 3D scene', progress: 50 + stage * 7 })
        const frame = requestAnimationFrame(() => setStage(stage + 1))
        return () => cancelAnimationFrame(frame)
    }, [stage, scenery, settled])
    useLayoutEffect(() => {
        gl.shadowMap.enabled = (active || preparing) && detailed
        return () => {
            gl.shadowMap.enabled = false
        }
    }, [gl, active, detailed, preparing])
    return (
        <>
            <group name="street" visible={active || preparing}>
                {stage >= 1 && (
                    <RoadNetworkMesh
                        reflections={reflections}
                        view={view}
                        center={center}
                        layers={layers}
                        site={scenery?.layout?.site ?? scenery?.anchors?.site}
                        scans={scans}
                    />
                )}
                {stage >= 2 && <Bridges center={center} view={view} layers={layers} />}
                {stage >= 2 && scenery?.model && <primitive object={scenery.model} />}
                {stage >= 3 &&
                    trees &&
                    scenery?.anchors?.trees &&
                    scenery.anchors.trees.map((sites, index) => (
                        <Trees key={index} trees={trees} sites={sites} />
                    ))}
                {stage >= 2 && scenery?.layout && (
                    <CityEnvironment
                        kit={kit}
                        stage={stage}
                        layout={scenery.layout}
                        trees={trees}
                        wall={scans?.wall}
                        active={active}
                    />
                )}
                {stage >= 4 && (
                    <>
                        {full && <RoadDetails kit={kit} view={view} center={center} />}
                        <TrafficSignals view={view} center={center} />
                        <Guardrails view={view} center={center} />
                    </>
                )}
                {stage >= 5 && (
                    <DynamicActors reflections={reflections} center={center} active={active} />
                )}
            </group>
            {stage >= 6 && (
                <SceneAtmosphere
                    active={active || preparing}
                    preparing={preparing}
                    compiled={compiled}
                    amount={amount}
                    camera={camera}
                    skies={skies}
                    ground={layers[0].positions}
                    floor={view.bounds_min.z - center.y - 0.06}
                    probes={detailed ? scenery?.probes : undefined}
                />
            )}
        </>
    )
}
