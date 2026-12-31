import { useEffect, useRef } from 'react'
import { useFrame } from '@react-three/fiber'
import {
    Box3, BufferAttribute, type BufferGeometry, Group, InstancedMesh, Mesh, Texture, type Vector3,
} from 'three'
import { estimateBytesUsed } from 'three/addons/utils/BufferGeometryUtils.js'
import type { StreetVisibility } from './streetVisibility'
import i18n from 'i18next'
import { notify } from '@/store/notices'
import { tileProgress } from '@/store/background'
import { readModel } from '@/api/modelFiles'
import { load, release } from './models'
import { tilePool, tileReader, type SceneTile } from './sceneTiles'
import { weatherSurfaces } from './weather'
import { spatialIndex } from './streetTriangles'
import { observedActor, sampleForRender } from './pose'
import { useCamera } from '@/store/camera'
import { useUI } from '@/store/uiStore'
import { sceneLod } from './sceneLod'

function tileDetail(model: Group) {
    // Detail files can span an entire block. The loaded GLB is stationary
    // and owned by this tile, but individual geometries can be instanced.
    const bounds = new Box3().setFromObject(model).expandByScalar(32)
    const unique = new Map<BufferGeometry, Mesh | null>()
    const images = new Set<Texture>()
    // Budget both CPU and graphics memory, including mipmaps and the
    // second, spatially sorted copy of any static index data.
    let bytes = 0
    model.traverse((mesh) => {
        if (!(mesh instanceof Mesh)) return
        mesh.castShadow = mesh.receiveShadow = true
        if (mesh instanceof InstancedMesh) {
            bytes += 2 * (mesh.instanceMatrix.array.byteLength + (mesh.instanceColor?.array.byteLength ?? 0))
        }
        const materials = Array.isArray(mesh.material) ? mesh.material : [mesh.material]
        for (const material of materials) {
            for (const map of Object.values(material)) if (map instanceof Texture) images.add(map)
        }
        const g = mesh.geometry
        unique.set(g, unique.has(g) ? null : mesh)
    })
    for (const map of images) {
        const image = map.image as { width: number; height: number } | undefined
        if (image) bytes += 10 * image.width * image.height
    }
    const batches: ReturnType<typeof spatialIndex>[] = []
    for (const [g, mesh] of unique) {
        bytes += 2 * estimateBytesUsed(g)
        const position = g.attributes.position
        const indices = g.index?.array
        if (
            !mesh || 'isInstancedMesh' in mesh || 'isSkinnedMesh' in mesh ||
            Array.isArray(mesh.material) || mesh.material.transparent ||
            g.groups.length || Object.keys(g.morphAttributes).length ||
            g.drawRange.start || g.drawRange.count < (indices?.length ?? 0) ||
            !(position instanceof BufferAttribute) || position.itemSize !== 3 ||
            !(position.array instanceof Float32Array) ||
            !(indices instanceof Uint32Array || indices instanceof Uint16Array) ||
            indices.length < 18_000 || indices.length % 3
        ) continue
        const batch = spatialIndex(g, position.array, indices, 18, 44, mesh.matrixWorld, 165)
        bytes += indices.byteLength
        batch.bind(mesh)
        batches.push(batch)
    }
    const lod = sceneLod(model)
    function update(views: StreetVisibility) {
        model.visible = views.intersects(bounds)
        if (!model.visible) return
        lod?.(views)
        for (const batch of batches) batch.update(views)
    }
    return { bytes, update }
}

export function SceneDetail({
    views,
    tiles,
    center,
    active,
    radius,
    reflections,
}: {
    reflections: import('./wetLights').WetLights
    views: StreetVisibility
    tiles: SceneTile[]
    center: Vector3
    active: boolean
    radius: number
}) {
    const root = useRef<Group>(null)
    const pool = useRef<ReturnType<typeof tilePool<Group>> | undefined>(undefined)
    const due = useRef(0)
    const residents = useRef(new Map<Group, ReturnType<typeof tileDetail>>())
    useEffect(() => {
        const parent = root.current!
        parent.position.copy(center).negate()
        const prepared = new WeakMap<Group, ReturnType<typeof tileDetail>>()
        function detach(model: Group) {
            residents.current.delete(model)
            parent.remove(model)
            return prepared.get(model)?.bytes ?? Infinity
        }
        const live = tilePool(
            tiles,
            tileReader(
                readModel,
                async (path, signal, bytes) => (await load(path, signal, bytes)).scene,
                24 * 1024 * 1024,
            ),
            (model) => {
                parent.add(model)
                let detail = prepared.get(model)
                if (!detail) {
                    if (model.userData.upAxis === 'Z') model.rotation.x = -Math.PI / 2
                    weatherSurfaces(model, reflections, center)
                    parent.updateWorldMatrix(true, false)
                    detail = tileDetail(model)
                    prepared.set(model, detail)
                }
                residents.current.set(model, detail)
                detail.update(views)
            },
            (model) => {
                detach(model)
                prepared.delete(model)
                release(model)
            },
            (error) => notify('warning', i18n.t('Scene detail unavailable'), String(error)),
            tileProgress('Loading scene tiles'),
            { maxBytes: 96 * 1024 * 1024, hide: detach },
        )
        pool.current = live
        due.current = 0
        return () => {
            pool.current = undefined
            live.dispose()
        }
    }, [tiles, center, views, reflections])
    useEffect(() => {
        if (!active) pool.current?.suspend()
        due.current = 0
    }, [active])
    useFrame(({ camera, clock }) => {
        if (!active || !pool.current) return
        for (const detail of residents.current.values()) detail.update(views)
        if (due.current > clock.elapsedTime) return
        due.current = clock.elapsedTime + 0.2
        const p = camera.position
        const view = useCamera.getState().view
        const frame = (view === 'hood' || view === 'chase') && sampleForRender()?.to
        const actor = frame ? observedActor(frame, useUI.getState().entityId) : undefined
        pool.current.update(
            p.x + center.x, -p.z - center.z, p.y + center.y, radius,
            (tile) => views.tile(tile.bounds, center),
            actor?.linear_velocity,
        )
    })
    return <group ref={root} name="Scene detail" />
}
