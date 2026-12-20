import { useLayoutEffect } from 'react'
import { useThree } from '@react-three/fiber'
import { PCFShadowMap } from 'three'
import { RoadNetworkMesh, type MapProps, type Layers } from './RoadNetworkMesh'
import { TrafficSignals } from './TrafficSignals'
import { DynamicActors } from './DynamicActors'
import { SceneAtmosphere } from './SceneAtmosphere'

export default function Street3DLayer({ view, center, layers }: MapProps & Layers) {
    const gl = useThree((s) => s.gl)
    useLayoutEffect(() => {
        gl.shadowMap.type = PCFShadowMap
        gl.shadowMap.enabled = true
        return () => {
            gl.shadowMap.enabled = false
        }
    }, [gl])
    return (
        <>
            <RoadNetworkMesh view={view} center={center} layers={layers} />
            <TrafficSignals view={view} center={center} />
            <DynamicActors center={center} />
            <SceneAtmosphere />
        </>
    )
}
