import type { ProjectModel } from '@/api/modelFiles'
import type { ProjectMap } from '@/lib/orthophoto'
import { useUI } from '@/store/uiStore'
import { SceneDetail } from './SceneDetail'
import { actorPose, sampleForRender } from './pose'
import { StreetVisibility, type MirrorPose } from './streetVisibility'
import type { ParkedVehicles } from './parkedVehicles'
import { WebGPURenderer } from 'three/webgpu'
import { wetLights } from './wetLights'
import { Bridges } from './Bridges'
import { RoadDetails } from './RoadDetails'
import { useStreetAssets } from './streetAssets'
import { CityEnvironment, Trees } from './CityEnvironment'
import { currentSequence, useCamera } from '@/store/camera'
import { usePreferences } from '@/store/preferences'
import { reportPreparation, usePreparation } from '@/store/loading'
import { useLayoutEffect, useCallback, useRef, useState, useMemo } from 'react'
import { useFrame, useThree } from '@react-three/fiber'
import { Mesh, type Object3D, type PerspectiveCamera, Vector3 } from 'three'
import { sky, useStreetWeather } from './weather'
import { siteTexture, twilight } from './streetscape'
import { RoadNetworkMesh, type MapProps, type Layers } from './RoadNetworkMesh'
import { TrafficSignals } from './TrafficSignals'
import { DynamicActors } from './DynamicActors'
import { SceneAtmosphere, useStreetSky } from './SceneAtmosphere'
import { Guardrails } from './Guardrails'
import { useScenery } from './useScenery'
import { cameraBuildings } from './cameraBuildings'
import type { cameraBookmark } from './CameraRig'

export default function Street3DLayer({
    bookmark,
    view,
    center,
    layers,
    active,
    camera,
    amount,
    onReady,
    onPresented,
    projectModel,
    aerial,
}: MapProps &
    Layers & {
        bookmark: ReturnType<typeof cameraBookmark>
        active: boolean
        camera: PerspectiveCamera
        amount: React.RefObject<number>
        onReady: () => void
        onPresented?: () => void
        projectModel?: ProjectModel
        aerial?: ProjectMap
    }) {
    const hiddenBody = useRef<Object3D | undefined>(undefined)
    const [stage, setStage] = useState(0)
    const street = useCamera((s) => s.street)
    useStreetWeather(street || active || stage === 6)
    const gl = useThree((s) => s.gl)
    const quality = usePreferences((s) => s.lighting)
    const detailed = quality !== 'performance'
    const full = quality === 'high' || quality === 'ultra'
    const reflections = useMemo(wetLights, [])
    const scenery = useScenery({ view, center, layers }, projectModel, full, reflections)
    const floor = (scenery?.ground?.level ?? view.bounds_min.z) - center.y - 0.06
    const atmosphere = useStreetSky(camera, layers[0].positions, floor)
    const site = scenery?.layout?.site ?? scenery?.anchors?.site
    const land = useMemo(() => site && siteTexture(site), [site])
    useLayoutEffect(() => () => {
        land?.map?.dispose()
        land?.illumination.dispose()
    }, [land])
    const buildings = scenery?.anchors?.buildings ?? scenery?.layout?.site.plots
    const skyline = scenery?.layout?.batches.skyline.matrices
    const ground = scenery?.model?.position.y ?? view.bounds_min.z - center.y
    useLayoutEffect(() => {
        if (!buildings?.length && !skyline?.length) return
        bookmark.buildings = cameraBuildings(buildings ?? [], ground, skyline)
        return () => { bookmark.buildings = undefined }
    }, [bookmark, buildings, ground, skyline])
    // Only materials explicitly labelled by a scene author follow the window switch.
    const windows = useMemo(() => {
        const lights = new Map<{ name: string, emissiveIntensity: number }, number>()
        scenery?.model?.traverse((node) => {
            if (!(node instanceof Mesh)) return
            for (const m of [node.material].flat()) {
                if (
                    typeof m.emissiveIntensity === 'number' &&
                    (m.name.startsWith('Windows ') || m.name === 'StreetLamp')
                )
                    lights.set(m, m.emissiveIntensity)
            }
        })
        return lights
    }, [scenery?.model])
    const views = useMemo(() => new StreetVisibility(), [])
    const parking = useRef<ParkedVehicles | undefined>(undefined)
    const point = useMemo(() => new Vector3(), [])
    // CameraRig updates at -0.5. All street layers then see the same lenses
    // before any instance selection or tile requests.
    useFrame(({ camera }) => {
        if (!active && stage !== 6) return
        let rear: MirrorPose | undefined
        const ui = useUI.getState()
        if (ui.mode === 'drive' && useCamera.getState().view === 'hood' && usePreferences.getState().rearMirror) {
            const sample = sampleForRender()
            const pose = sample && actorPose(sample, center, point, ui.entityId)
            if (pose?.actor && 'Rectangle' in pose.actor.footprint) {
                const { length, width } = pose.actor.footprint.Rectangle
                rear = { point, yaw: pose.yaw, pitch: pose.pitch, length, width, height: pose.actor.height }
            }
        }
        const viewMode = useCamera.getState().view
        views.update(camera, rear, gl.domElement.height, viewMode === 'hood' || viewMode === 'chase')
        scenery?.lod?.(views)
        const prefs = usePreferences.getState()
        const parked = prefs.detailedVehicle && (prefs.detailScope === 'nearby' ||
            (prefs.detailScope === 'drive' && ui.mode === 'drive'))
        if (parking.current && !scenery?.instances) parking.current.group.visible = false
        scenery?.instances?.(views, quality, parked ? parking.current : undefined)
    }, -0.25)
    useFrame(({ camera }) => {
        if (active && (scenery?.timeline || scenery?.pickup || scenery?.gates)) {
            const mode = useUI.getState().mode
            const sample = mode === 'drive' || mode === 'simulate' ? sampleForRender() : undefined
            scenery.timeline?.seek(currentSequence(useCamera.getState())?.sceneTime ?? sample?.time ?? 0)
            scenery.pickup?.(camera.position, sample)
            scenery.gates?.(camera.position, sample)
        }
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
    const switching = usePreparation((s) => s.switching)
    useLayoutEffect(() => {
        if (switching !== 'applying' || !street || !settled || !scenery || stage < 7) return
        // Let the quality-dependent layout and material effects publish their results.
        const frame = requestAnimationFrame(() =>
            usePreparation.setState({ switching: 'presenting' }),
        )
        return () => cancelAnimationFrame(frame)
    }, [switching, street, settled, scenery, stage])
    const finishSwitch = useCallback(() => {
        if (usePreparation.getState().switching === 'presenting')
            usePreparation.setState({ switching: undefined })
    }, [])
    const standby = stage === 5 && !street
    const [actorsReady, setActorsReady] = useState(false)
    const actorsPrepared = useCallback(() => setActorsReady(true), [])
    const preparing = stage === 6
    useLayoutEffect(() => {
        if (!scenery || stage >= 6) return
        if (!settled) {
            reportPreparation('Loading materials and trees')
            return
        }
        if (!stage && gl instanceof WebGPURenderer) {
            // Spread initial uploads and mipmap generation across frames. Otherwise
            // the first draw has to transfer every large texture in one submission.
            const queue = [
                ...(scans
                    ? [scans.asphalt, scans.paving, scans.grass, ...Object.values(scans.wall)]
                    : []),
                ...(trees?.flatMap((t) => [t.wood.map, t.leaf.map]) ?? []),
                ...(skies ? [skies.day, skies.dusk] : []),
                ...(kit ? [kit.color, kit.surface] : []),
            ]
            let index = 0
            let frame: number
            const upload = () => {
                if (index === queue.length) return setStage(1)
                reportPreparation('Processing materials', index / queue.length)
                try {
                    gl.initTexture(queue[index++])
                } catch {
                    // Defer to the normal render path and its device-loss recovery.
                    setStage(1)
                    return
                }
                frame = requestAnimationFrame(upload)
            }
            frame = requestAnimationFrame(upload)
            return () => cancelAnimationFrame(frame)
        }
        // Background loading stops before the street renderer takes over the canvas.
        if (standby) return
        // Fold the arrival models into the existing street compile. A missing
        // asset or slow connection must never hold the camera indefinitely.
        if (stage === 5 && !actorsReady) {
            reportPreparation('Loading 3D assets')
            const timeout = window.setTimeout(actorsPrepared, 2400)
            return () => clearTimeout(timeout)
        }
        const frame = requestAnimationFrame(() => setStage(stage + 1))
        return () => cancelAnimationFrame(frame)
    }, [stage, scenery, settled, gl, scans, trees, skies, kit, standby, actorsReady, actorsPrepared])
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
                        views={views}
                        reflections={full ? reflections : undefined}
                        view={view}
                        center={center}
                        layers={layers}
                        ground={scenery?.ground}
                        country={scenery?.model?.userData.movaraSignals?.country}
                        aerial={aerial}
                        land={land}
                        scans={scans}
                    />
                )}
                {stage >= 2 && (
                    <Bridges
                        center={center}
                        view={view}
                        layers={layers}
                        grade={scenery?.ground?.level}
                        markPiers={scenery?.ground?.markPiers}
                        customBridges={scenery?.ground?.customBridges}
                    />
                )}
                {stage >= 2 && scenery?.model && <primitive object={scenery.model} />}
                {stage >= 2 && !!scenery?.tiles?.length && (
                    <SceneDetail
                        reflections={reflections}
                        views={views}
                        tiles={scenery.tiles}
                        center={center}
                        active={active}
                        radius={full ? 470 : detailed ? 340 : 190}
                    />
                )}
                {stage >= 3 &&
                    trees &&
                    scenery?.anchors?.trees &&
                    scenery.anchors.trees.map((sites, index) => (
                        <Trees key={index} trees={trees} sites={sites} views={views} large={scenery.anchors?.large} />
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
                        <TrafficSignals view={view} center={center} style={scenery?.model?.userData.movaraSignals} detailed={detailed} />
                        <Guardrails view={view} center={center} views={views} />
                    </>
                )}
                <DynamicActors
                    network={view}
                    parking={parking}
                    views={views}
                    hiddenBody={hiddenBody}
                    reflections={full || scenery?.model || scenery?.tiles ? reflections : undefined}
                    center={center}
                    active={active}
                    preparing={stage < 7}
                    onPrepared={stage === 5 && street && !actorsReady ? actorsPrepared : undefined}
                />
            </group>
            {stage >= 6 && (
                <SceneAtmosphere
                    hiddenBody={hiddenBody}
                    center={center}
                    active={active || preparing}
                    preparing={preparing}
                    compiled={compiled}
                    onPresented={onPresented ?? (switching === 'presenting' ? finishSwitch : undefined)}
                    amount={amount}
                    camera={camera}
                    skies={skies}
                    atmosphere={atmosphere}
                    floor={floor}
                    land={land}
                    probes={detailed ? scenery?.probes : undefined}
                />
            )}
        </>
    )
}
