import { useEffect, useRef } from 'react'
import { useFrame } from '@react-three/fiber'
import { Box3, Group, Mesh, type Vector3 } from 'three'
import type { StreetVisibility } from './streetVisibility'
import i18n from 'i18next'
import { notify } from '@/store/notices'
import { tileProgress } from '@/store/background'
import { load, release } from './models'
import { tilePool, type SceneTile } from './sceneTiles'
import { weatherSurfaces } from './weather'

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
    const residents = useRef(new Map<Group, Box3>())
    useEffect(() => {
        const parent = root.current!
        parent.position.copy(center).negate()
        const live = tilePool(
            tiles,
            async (path, signal) => (await load(path, signal)).scene,
            (model) => {
                if (model.userData.upAxis === 'Z') model.rotation.x = -Math.PI / 2
                weatherSurfaces(model)
                model.traverse((o) => {
                    if (o instanceof Mesh) o.castShadow = o.receiveShadow = true
                })
                parent.add(model)
                parent.updateWorldMatrix(true, false)
                // Use actual geometry after decoding. Bounds in the tile
                // catalogue only describe its footprint before loading.
                residents.current.set(model, new Box3().setFromObject(model).expandByScalar(32))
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
        for (const [group, bounds] of residents.current) group.visible = views.intersects(bounds)
        if (due.current > clock.elapsedTime) return
        due.current = clock.elapsedTime + 0.2
        const p = camera.position
        pool.current.update(p.x + center.x, -p.z - center.z, p.y + center.y, radius,
            (tile) => views.tile(tile.bounds, center))
    })
    return <group ref={root} name="Scene detail" />
}
