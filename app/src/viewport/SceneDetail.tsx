import { useEffect, useRef } from 'react'
import { useFrame } from '@react-three/fiber'
import { Box3, BufferAttribute, type BufferGeometry, Group, Mesh, type Vector3 } from 'three'
import type { StreetVisibility } from './streetVisibility'
import i18n from 'i18next'
import { notify } from '@/store/notices'
import { tileProgress } from '@/store/background'
import { load, release } from './models'
import { tilePool, type SceneTile } from './sceneTiles'
import { weatherSurfaces } from './weather'
import { spatialIndex } from './streetTriangles'

function tileDetail(model: Group) {
    // Detail files can span an entire block. The loaded GLB is stationary
    // and owned by this tile, but individual geometries can be instanced.
    const bounds = new Box3().setFromObject(model).expandByScalar(32)
    const unique = new Map<BufferGeometry, Mesh | null>()
    model.traverse((mesh) => {
        if (!(mesh instanceof Mesh)) return
        mesh.castShadow = mesh.receiveShadow = true
        const g = mesh.geometry
        unique.set(g, unique.has(g) ? null : mesh)
    })
    const batches: ReturnType<typeof spatialIndex>[] = []
    for (const [g, mesh] of unique) {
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
        batch.bind(mesh)
        batches.push(batch)
    }
    return (views: StreetVisibility) => {
        model.visible = views.intersects(bounds)
        if (model.visible) for (const batch of batches) batch.update(views)
    }
}

export function SceneDetail({
    views,
    tiles,
    center,
    active,
    radius,
}: {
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
        const live = tilePool(
            tiles,
            async (path, signal) => (await load(path, signal)).scene,
            (model) => {
                if (model.userData.upAxis === 'Z') model.rotation.x = -Math.PI / 2
                weatherSurfaces(model)
                parent.add(model)
                parent.updateWorldMatrix(true, false)
                // Use actual geometry after decoding. Bounds in the tile
                // catalogue only describe its footprint before loading.
                residents.current.set(model, tileDetail(model))
            },
            (model) => {
                residents.current.delete(model)
                parent.remove(model)
                release(model)
            },
            (error) => notify('warning', i18n.t('Scene detail unavailable'), String(error)),
            tileProgress('Loading scene tiles'),
        )
        pool.current = live
        due.current = 0
        return () => {
            pool.current = undefined
            live.dispose()
        }
    }, [tiles, center])
    useEffect(() => {
        if (!active) pool.current?.suspend()
        due.current = 0
    }, [active])
    useFrame(({ camera, clock }) => {
        if (!active || !pool.current) return
        for (const update of residents.current.values()) update(views)
        if (due.current > clock.elapsedTime) return
        due.current = clock.elapsedTime + 0.2
        const p = camera.position
        pool.current.update(p.x + center.x, -p.z - center.z, p.y + center.y, radius,
            (tile) => views.tile(tile.bounds, center))
    })
    return <group ref={root} name="Scene detail" />
}
