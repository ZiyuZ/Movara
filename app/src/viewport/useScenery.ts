import { demo } from '@/wasm/transport'
import { notify } from '@/store/notices'
import { useEffect, useState } from 'react'
import { Mesh, Matrix4, Vector3, type Group } from 'three'
import i18n from 'i18next'
import { apiBase } from '@/api/http'
import type { AssetManifest } from '@/generated'
import { usePreferences } from '@/store/preferences'
import { usePreparation } from '@/store/loading'
import { load, release } from './models'
import { weatherSurfaces } from './weather'
import { species } from './foliage'
import { pack, type Batch, type cityLayout } from './cityLayout'
import type { Layers, MapProps } from './RoadNetworkMesh'

type Scenery = {
    model?: Group
    layout?: ReturnType<typeof cityLayout>
    anchors?: ReturnType<typeof attachments>
}

// Read world matrices after centering, including any nested Blender transforms.
function attachments(model: Group) {
    const blocks = new Map<string, Batch[]>()
    const lamps: import('./streetscape').SitePlan['lamps'] = []
    const origin = new Vector3()
    model.updateMatrixWorld(true)
    model.traverse((node) => {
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

export function useScenery(
    { view, center, layers }: MapProps & Layers,
    name: string | undefined,
    full: boolean,
) {
    const city = usePreferences((s) => s.city)
    const source = usePreferences((s) => s.scenery)
    const [result, set] = useState<Scenery>()
    useEffect(() => {
        const ctrl = new AbortController()
        const { signal } = ctrl
        let worker: Worker | undefined
        let model: Group | undefined
        set(undefined)
        async function prepare() {
            if (!city) {
                set({})
                return
            }
            if (!demo && source === 'project' && name) {
                usePreparation.setState({ phase: 'Loading project model', progress: 12 })
                try {
                    const reply = await fetch(new URL('assets/manifest', apiBase), { signal })
                    if (!reply.ok) throw new Error(reply.statusText)
                    const { scenes }: AssetManifest = await reply.json()
                    const path = Object.entries(scenes).find(([k]) => key(k) === key(name))?.[1]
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
                            if (o instanceof Mesh) o.castShadow = o.receiveShadow = true
                        })
                        set({ model, anchors: attachments(model) })
                        return
                    }
                } catch (error) {
                    if (signal.aborted) return
                    notify('warning', i18n.t('Project scenery unavailable'), String(error))
                }
            }
            if (signal.aborted) return
            usePreparation.setState({ phase: 'Building city layout', progress: 21 })
            worker = new Worker(new URL('./cityLayout.worker.ts', import.meta.url), {
                type: 'module',
            })
            worker.onmessage = ({ data }: MessageEvent<Scenery['layout']>) => {
                worker?.terminate()
                if (!signal.aborted) set({ layout: data })
            }
            worker.onerror = (event) => {
                worker?.terminate()
                if (signal.aborted) return
                notify('error', i18n.t('Could not build city layout'), event.message)
                set({})
            }
            const { bounds_min, bounds_max, road_surfaces, crosswalks, signals, junction_centers } =
                view
            const geometry = layers.map(({ positions }) => ({ positions: positions.slice() }))
            worker.postMessage(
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
                    full,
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
    }, [view, center, layers, name, city, source, full])
    return result
}
