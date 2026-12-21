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
    const city = usePreferences((s) => s.city)
    const layout = useMemo(
        () => (city ? cityLayout({ view, center, layers }) : null),
        [view, center, layers, city],
    )
    useLayoutEffect(() => {
        gl.shadowMap.enabled = active
        return () => {
            gl.shadowMap.enabled = false
        }
    }, [gl, active])
    return (
        <>
            <group name="street" visible={active}>
                <RoadNetworkMesh view={view} center={center} layers={layers} site={layout?.site} />
                {layout && <CityEnvironment batches={layout.batches} active={active} />}
                <TrafficSignals view={view} center={center} />
                <DynamicActors center={center} />
            </group>
            <SceneAtmosphere active={active} camera={camera} />
        </>
    )
}
