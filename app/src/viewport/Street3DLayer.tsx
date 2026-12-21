import { RoadDetails } from './RoadDetails'
import { useStreetAssets } from './streetAssets'
import { CityEnvironment } from './CityEnvironment'
import { usePreferences } from '@/store/preferences'
import { cityLayout } from './cityLayout'
import { useLayoutEffect, useMemo } from 'react'
import { useThree } from '@react-three/fiber'
import { type PerspectiveCamera } from 'three'
import { RoadNetworkMesh, type MapProps, type Layers } from './RoadNetworkMesh'
import { TrafficSignals } from './TrafficSignals'
import { DynamicActors } from './DynamicActors'
import { SceneAtmosphere } from './SceneAtmosphere'

export default function Street3DLayer({
    view,
    center,
    layers,
    active,
    camera,
}: MapProps & Layers & { active: boolean; camera: PerspectiveCamera }) {
    const gl = useThree((s) => s.gl)
    const quality = usePreferences((s) => s.lighting)
    const city = usePreferences((s) => s.city)
    const detailed = quality !== 'performance'
    const full = quality === 'high' || quality === 'ultra'
    const { scans, skies, trees } = useStreetAssets(detailed, city, full)
    const layout = useMemo(
        () => (city ? cityLayout({ view, center, layers }, full) : null),
        [view, center, layers, city, full],
    )
    useLayoutEffect(() => {
        gl.shadowMap.enabled = active && quality !== 'performance'
        return () => {
            gl.shadowMap.enabled = false
        }
    }, [gl, active, quality])
    return (
        <>
            <group name="street" visible={active}>
                <RoadNetworkMesh
                    view={view}
                    center={center}
                    layers={layers}
                    site={layout?.site}
                    scans={scans}
                />
                {layout && (
                    <CityEnvironment
                        layout={layout}
                        trees={trees}
                        wall={scans?.wall}
                        active={active}
                    />
                )}
                {full && <RoadDetails view={view} center={center} />}
                <TrafficSignals view={view} center={center} />
                <DynamicActors center={center} />
            </group>
            <SceneAtmosphere active={active} camera={camera} skies={skies} />
        </>
    )
}
