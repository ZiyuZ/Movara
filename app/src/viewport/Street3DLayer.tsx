import { Crossings } from './Crossings'
import { RoadDetails } from './RoadDetails'
import { useStreetAssets } from './streetAssets'
import { CityEnvironment } from './CityEnvironment'
import { usePreferences } from '@/store/preferences'
import { usePreparation } from '@/store/loading'
import { useLayoutEffect, useCallback, useState } from 'react'
import { useThree } from '@react-three/fiber'
import type { PerspectiveCamera } from 'three'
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
    const gl = useThree((s) => s.gl)
    const quality = usePreferences((s) => s.lighting)
    const detailed = quality !== 'performance'
    const full = quality === 'high' || quality === 'ultra'
    const scenery = useScenery({ view, center, layers }, projectName, full)
    const { scans, skies, trees, settled } = useStreetAssets(detailed, !!scenery?.layout, full)
    const [stage, setStage] = useState(0)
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
                        view={view}
                        center={center}
                        layers={layers}
                        site={scenery?.layout?.site}
                        scans={scans}
                    />
                )}
                {stage >= 2 && scenery?.model && <primitive object={scenery.model} />}
                {stage >= 2 && scenery?.layout && (
                    <CityEnvironment
                        stage={stage}
                        layout={scenery.layout}
                        trees={trees}
                        wall={scans?.wall}
                        active={active}
                    />
                )}
                {stage >= 4 && (
                    <>
                        {full && <RoadDetails view={view} center={center} />}
                        <Crossings view={view} center={center} street />
                        <TrafficSignals view={view} center={center} />
                        <Guardrails view={view} center={center} />
                    </>
                )}
                {stage >= 5 && <DynamicActors center={center} active={active} />}
            </group>
            {stage >= 6 && (
                <SceneAtmosphere
                    active={active || preparing}
                    preparing={preparing}
                    compiled={compiled}
                    amount={amount}
                    camera={camera}
                    skies={skies}
                />
            )}
        </>
    )
}
