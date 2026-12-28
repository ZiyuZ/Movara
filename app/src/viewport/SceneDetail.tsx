import { useEffect, useRef } from 'react'
import { useFrame } from '@react-three/fiber'
import { Group, Mesh, type Vector3 } from 'three'
import i18n from 'i18next'
import { notify } from '@/store/notices'
import { tileProgress } from '@/store/background'
import { load, release } from './models'
import { tilePool, type SceneTile } from './sceneTiles'
import { weatherSurfaces } from './weather'

export function SceneDetail({
    tiles,
    center,
    active,
    radius,
}: {
    tiles: SceneTile[]
    center: Vector3
    active: boolean
    radius: number
}) {
    const root = useRef<Group>(null)
    const pool = useRef<ReturnType<typeof tilePool<Group>> | undefined>(undefined)
    const due = useRef(0)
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
            },
            (model) => {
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
        if (!active || !pool.current || due.current > clock.elapsedTime) return
        due.current = clock.elapsedTime + 0.25
        const p = camera.position
        pool.current.update(p.x + center.x, -p.z - center.z, p.y + center.y, radius)
    })
    return <group ref={root} name="Scene detail" />
}
