import { demo } from '@/wasm/transport'
import { notify } from '@/store/notices'
import { useEffect, useState } from 'react'
import { Box3, Mesh, Matrix4, Vector3, type Group } from 'three'
import i18n from 'i18next'
import { apiBase } from '@/api/http'
import type { AssetManifest } from '@/generated'
import { usePreferences } from '@/store/preferences'
import { usePreparation } from '@/store/loading'
import { load, release } from './models'
import { weatherSurfaces } from './weather'
import { species } from '@/lib/streetFiles'
import { pack, type Batch, type cityLayout } from './cityLayout'
import type { Layers, MapProps } from './RoadNetworkMesh'

type Scenery = {
    probes?: import('./skyVisibility').Visibility
    model?: Group
    layout?: ReturnType<typeof cityLayout>
    anchors?: ReturnType<typeof attachments>
}

// Read world matrices after centering, including any nested Blender transforms.
function attachments(model: Group) {
    const blocks = new Map<string, Batch[]>()
    const buildings: import('./skyVisibility').Building[] = []
    const box = new Box3()
    const lamps: import('./streetscape').SitePlan['lamps'] = []
    const origin = new Vector3()
    model.updateMatrixWorld(true)
    model.traverse((node) => {
        // Ignore merged street furniture and map-wide batches. Only the
        // envelopes of individual buildings contribute to the skyline.
        if (node instanceof Mesh) {
            if (!node.geometry.boundingBox) node.geometry.computeBoundingBox()
            box.copy(node.geometry.boundingBox).applyMatrix4(node.matrixWorld)
            const w = box.max.x - box.min.x,
                d = box.max.z - box.min.z
            if (w >= 5 && d >= 5 && w < 125 && d < 125 && box.max.y - box.min.y > 7) {
                buildings.push({
                    x: box.min.x + w / 2,
                    z: box.min.z + d / 2,
                    w,
                    d,
                    a: 0,
                    height: box.max.y - model.position.y,
                })
            }
        }
        const {
            movara,
            radius,
            height,
            yaw = 0,
            tint,
            species: index = 0,
            intensity = 1,
        } = node.userData
        if (movara !== 'tree' && movara !== 'lamp') return
        const { x, z } = origin.setFromMatrixPosition(node.matrixWorld)
        if (movara === 'lamp') {
            lamps.push({ x, z, a: yaw, radius: radius ?? 16, intensity })
        } else if (species[index] && radius > 0 && height > 0) {
            // Bound each batch separately so off-camera streets can be culled.
            const key = Math.floor(x / 88) + ',' + Math.floor(z / 88)
            let trees = blocks.get(key)
            if (!trees) {
                trees = species.map((): Batch => [])
                blocks.set(key, trees)
            }
            trees[index].push({
                matrix: new Matrix4()
                    .makeRotationY(yaw)
                    .scale(new Vector3(radius, height, radius))
                    .setPosition(origin),
                color: tint ?? '#c2ccaa',
            })
        }
    })
    return {
        buildings,
        trees: blocks.size ? Array.from(blocks.values(), (block) => block.map(pack)) : undefined,
        site: lamps.length
            ? { lamps, plots: [], beds: [], outlets: [], shadows: [], project: true }
            : undefined,
    }
}
const key = (name: string) =>
    name
        .replace(/\.movara\.json$/i, '')
        .replace(/[\s_-]/g, '')
        .toLowerCase()

const isSquare = (name?: string) => !!name && key(name) === 'xinjiekousquare'
async function sceneryPath(name: string, signal: AbortSignal) {
    if (demo) return isSquare(name) ? 'assets/scenes/XinjiekouSquare.glb' : undefined
    const reply = await fetch(new URL('assets/manifest', apiBase), { signal })
    if (!reply.ok) throw new Error(reply.statusText)
    const { scenes }: AssetManifest = await reply.json()
    return Object.entries(scenes).find(([k]) => key(k) === key(name))?.[1]
}

export function useScenery(
    { view, center, layers }: MapProps & Layers,
    name: string | undefined,
    full: boolean,
) {
    const city = usePreferences((s) => s.city)
    const source = usePreferences((s) => s.scenery)
    const fullLayout = full && !(demo && source === 'project' && isSquare(name))
    const [result, set] = useState<Scenery>()
    useEffect(() => {
        const ctrl = new AbortController()
        const { signal } = ctrl
        let worker: Worker | undefined
        let model: Group | undefined
        set(undefined)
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
            if (source === 'project' && name) {
                usePreparation.setState({ phase: 'Loading project model', progress: 12 })
                try {
                    const path = await sceneryPath(name, signal)
                    if (path) {
                        model = (await load(path, signal)).scene
                        if (signal.aborted) {
                            release(model)
                            return
                        }
                        // Blender's default glTF export already maps Z up to Y up.
                        if (model.userData.upAxis === 'Z') model.rotation.x = -Math.PI / 2
                        model.position.copy(center).negate()
                        weatherSurfaces(model)
                        model.traverse((o) => {
                            if (!(o instanceof Mesh)) return
                            const materials = Array.isArray(o.material) ? o.material : [o.material]
                            o.receiveShadow = true
                            o.castShadow = materials.some((m) => !m.transparent || m.alphaTest > 0)
                            for (const m of materials) {
                                // Grazing views of tiled paving and curtain walls.
                                for (const map of [m.map, m.normalMap, m.roughnessMap, m.emissiveMap])
                                    if (map?.generateMipmaps) map.anisotropy = 4
                            }
                        })
                        const anchors = attachments(model)
                        const project = { model, anchors }
                        if (!anchors.buildings.length) set(project)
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
            }
            if (signal.aborted) return
            usePreparation.setState({ phase: 'Building city layout', progress: 21 })
            const { bounds_min, bounds_max, road_surfaces, crosswalks, signals, junction_centers } =
                view
            const geometry = layers.map(({ positions }) => ({ positions: positions.slice() }))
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
            if (model) release(model)
        }
    }, [view, center, layers, name, city, source, fullLayout])
    return result
}
