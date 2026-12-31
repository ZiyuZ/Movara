import { readVisibility } from './skyVisibility'
import { sceneLod } from './sceneLod'
import { sceneGround, type SceneGround } from './sceneGround'
import type { ProjectModel } from '@/api/modelFiles'
import { barrierArms } from './barrierArms'
import { pickupBoard } from './pickupBoard'
import { sceneTimeline } from './sceneTimeline'
import { sceneAnchors, sceneRoofs } from './sceneAnchors'
import { sceneTiles, type SceneTile } from './sceneTiles'
import { demo } from '@/wasm/transport'
import { notify } from '@/store/notices'
import { useEffect, useState } from 'react'
import { staticInstances } from './sceneInstances'
import { Box3, InstancedMesh, Mesh, Matrix4, Vector3, type Group } from 'three'
import i18n from 'i18next'
import { usePreferences } from '@/store/preferences'
import { reportPreparation } from '@/store/loading'
import { load, release } from './models'
import { weatherSurfaces } from './weather'
import { species } from '@/lib/streetFiles'
import { pack, type Batch, type cityLayout } from './cityLayout'
import type { Layers, MapProps } from './RoadNetworkMesh'

type Scenery = {
    gates?: ReturnType<typeof barrierArms>
    pickup?: ReturnType<typeof pickupBoard>
    timeline?: ReturnType<typeof sceneTimeline>
    ground?: SceneGround
    tiles?: SceneTile[]
    probes?: import('./skyVisibility').Visibility
    model?: Group
    lod?: ReturnType<typeof sceneLod>
    instances?: ReturnType<typeof staticInstances>
    layout?: ReturnType<typeof cityLayout>
    anchors?: ReturnType<typeof attachments>
}

// Read world matrices after centering, including any nested Blender transforms.
function attachments(model: Group) {
    // Large maps can opt in to fewer, larger tree batches.
    const size = model.userData.movaraTreeBlock
    const span = Number.isFinite(size) && size >= 32 && size <= 512 ? size : 88
    const blocks = new Map<string, Batch[]>()
    const box = new Box3()
    const lamps: import('./streetscape').SitePlan['lamps'] = []
    const origin = new Vector3()
    model.updateMatrixWorld(true)
    const buildings = sceneRoofs(model.userData.movaraRoofs, model.matrixWorld)
    const estimateBuildings = !buildings.length
    const instance = new Matrix4()
    function addBuilding(bounds: Box3, matrix: Matrix4) {
        box.copy(bounds).applyMatrix4(matrix)
        const w = box.max.x - box.min.x,
            d = box.max.z - box.min.z
        if (w >= 5 && d >= 5 && w < 125 && d < 125 && box.max.y - box.min.y > 7) {
            buildings.push({
                x: box.min.x + w / 2,
                z: box.min.z + d / 2,
                w,
                d,
                a: 0,
                base: box.min.y - model.position.y,
                height: box.max.y - model.position.y,
            })
        }
    }
    model.traverse((node) => {
        // Ignore merged street furniture and map-wide batches. Only the
        // envelopes of individual buildings contribute to the skyline.
        if (estimateBuildings && node instanceof Mesh) {
            if (!node.geometry.boundingBox) node.geometry.computeBoundingBox()
            const bounds = node.geometry.boundingBox
            if (!bounds) return
            if (node instanceof InstancedMesh) {
                for (let i = 0; i < node.count; i++) {
                    node.getMatrixAt(i, instance)
                    addBuilding(bounds, instance.premultiply(node.matrixWorld))
                }
            } else addBuilding(bounds, node.matrixWorld)
        }
        if(node.userData.movara==='tree'||node.userData.movara==='lamp'){
            attach(node.userData,origin.setFromMatrixPosition(node.matrixWorld))
        }
    })
    sceneAnchors(model.userData.movaraAnchors, model.matrixWorld, attach)
    function attach(marker: Group['userData'], position: Vector3){
        const {
            movara,
            radius,
            height,
            yaw = 0,
            tint,
            species: index = 0,
            intensity = 1,
        } = marker
        const { x, z } = position
        if (movara === 'lamp') {
            lamps.push({
                x, z, a: yaw, radius: radius ?? 16, intensity,
                storefront: marker.circuit === 'windows',
            })
        } else if (species[index] && radius > 0 && height > 0) {
            // Bound each batch separately so off-camera streets can be culled.
            const key = Math.floor(x / span) + ',' + Math.floor(z / span)
            let trees = blocks.get(key)
            if (!trees) {
                trees = species.map((): Batch => [])
                blocks.set(key, trees)
            }
            trees[index].push({
                matrix: new Matrix4()
                    .makeRotationY(yaw)
                    .scale(new Vector3(radius, height, radius))
                    .setPosition(position),
                color: tint ?? '#c2ccaa',
            })
        }
    }
    // Hundreds of independent tree batches cost more to submit than the
    // distant foliage itself. Large scenes share one LOD pass per species.
    const rows = Array.from(blocks.values())
    const large = Number.isFinite(size) && rows.length > 24
    const groups = large ? [species.map((_, i) => rows.flatMap((block) => block[i]))] : rows
    return {
        buildings,
        trees: groups.length ? groups.map((block) => block.map(pack)) : undefined,
        large,
        site: lamps.length
            ? { lamps, plots: [], beds: [], outlets: [], shadows: [], project: true }
            : undefined,
    }
}
export function useScenery(
    { view, center, layers }: MapProps & Layers,
    project: ProjectModel | undefined,
    full: boolean,
    reflections: import('./wetLights').WetLights,
) {
    const city = usePreferences((s) => s.city)
    const source = usePreferences((s) => s.scenery)
    // A session and its editable network can have different view objects.
    // Only procedural scenery depends on lane geometry and quality level.
    const [missing, markMissing] = useState<ProjectModel>()
    const asset = city && source === 'project' && project !== missing ? project : undefined
    const layoutView = city && !asset ? view : undefined
    const layoutLayers = layoutView ? layers : undefined
    const fullLayout = !!layoutView && full && !(demo && source === 'project' && project?.square)
    useEffect(() => markMissing(undefined), [project, city, source])
    // Detach the previous primitive on the same commit that changes its source.
    // Its bitmaps are closed by the subsequent effect cleanup.
    const [result, publish] = useState<{ asset?: ProjectModel; scene: Scenery }>()
    useEffect(() => {
        const ctrl = new AbortController()
        const { signal } = ctrl
        let worker: Worker | undefined
        let model: Group | undefined
        let timeline: ReturnType<typeof sceneTimeline>
        const set = (scene: Scenery) => publish({ asset, scene })
        publish(undefined)
        function startWorker(project: Scenery = {}) {
            const task = new Worker(new URL('./cityLayout.worker.ts', import.meta.url), {
                type: 'module',
            })
            worker = task
            task.onmessage = ({ data }: MessageEvent<Pick<Scenery, 'layout' | 'probes'>>) => {
                task.terminate()
                if (!signal.aborted) set({ ...project, ...data })
            }
            task.onerror = (event) => {
                task.terminate()
                if (signal.aborted) return
                notify('error', i18n.t('Could not build city layout'), event.message)
                set(project)
            }
            return task
        }
        async function prepare() {
            if (!city) {
                set({})
                return
            }
            if (asset) {
                reportPreparation('Loading project model')
                try {
                    const file = await asset.take(signal)
                    if (file) {
                        const { path, bytes } = file
                        signal.throwIfAborted()
                        reportPreparation('Decoding project model')
                        const gltf = await load(path, signal, bytes)
                        model = gltf.scene
                        if (signal.aborted) {
                            release(model)
                            return
                        }
                        // Blender's default glTF export already maps Z up to Y up.
                        if (model.userData.upAxis === 'Z') model.rotation.x = -Math.PI / 2
                        model.position.copy(center).negate()
                        weatherSurfaces(model, reflections, center)
                        model.traverse((o) => {
                            if (!(o instanceof Mesh)) return
                            const materials = Array.isArray(o.material) ? o.material : [o.material]
                            o.receiveShadow = true
                            o.castShadow = materials.some((m) => !m.transparent || m.alphaTest > 0)
                            for (const m of materials) {
                                // Grazing views of tiled paving and curtain walls.
                                for (const map of [
                                    m.map,
                                    m.normalMap,
                                    m.roughnessMap,
                                    m.emissiveMap,
                                ])
                                    if (map?.generateMipmaps) map.anisotropy = 4
                            }
                        })
                        const probes = await readVisibility(model.userData.movaraSky, model.position)
                        delete model.userData.movaraSky
                        if (signal.aborted) return
                        const anchors = attachments(model)
                        // Exported tree and lamp markers have been baked into
                        // instance buffers. Keep animated nodes and markers
                        // with children intact, and retire empty static leaves.
                        if (!gltf.animations.length || model.userData.movaraTreeBlock) {
                            for (let i = model.children.length - 1; i >= 0; i--) {
                                const node = model.children[i]
                                if (node.children.length || node.type !== 'Object3D') continue
                                if (
                                    node.userData.movara === 'tree' ||
                                    node.userData.movara === 'lamp'
                                )
                                    model.remove(node)
                            }
                        }
                        const tiles = sceneTiles(path, model.userData.movaraTiles)
                        const ground = sceneGround(model.userData.movaraGround)
                        timeline = sceneTimeline(model, gltf.animations)
                        const pickup = pickupBoard(model)
                        const gates = barrierArms(model)
                        const instances = staticInstances(model)
                        const project = {
                            model,
                            anchors,
                            tiles,
                            ground,
                            timeline,
                            pickup,
                            gates,
                            instances,
                            lod: sceneLod(model),
                        }
                        if (probes || !anchors.buildings.length) set({ ...project, probes })
                        else {
                            const task = startWorker(project)
                            task.postMessage({
                                buildings: anchors.buildings,
                                ground: model.position.y,
                            })
                        }
                        return
                    }
                } catch (error) {
                    if (signal.aborted) return
                    notify('warning', i18n.t('Project scenery unavailable'), String(error))
                }
                if (!signal.aborted) markMissing(asset)
                return
            }
            if (signal.aborted || !layoutView || !layoutLayers) return
            reportPreparation('Building city layout')
            const { bounds_min, bounds_max, road_surfaces, crosswalks, signals, junction_centers } =
                layoutView
            const geometry = layoutLayers.map(({ positions }) => ({ positions: positions.slice() }))
            startWorker().postMessage(
                {
                    view: {
                        bounds_min,
                        bounds_max,
                        road_surfaces,
                        crosswalks,
                        signals,
                        junction_centers,
                    },
                    center,
                    full: fullLayout,
                    layers: geometry,
                },
                geometry.map((g) => g.positions.buffer),
            )
        }
        void prepare()
        return () => {
            ctrl.abort()
            worker?.terminate()
            timeline?.dispose()
            if (model) release(model)
        }
    }, [layoutView, center, layoutLayers, asset, city, fullLayout, reflections])
    return result?.asset === asset ? result?.scene : undefined
}
