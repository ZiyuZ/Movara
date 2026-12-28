import { useEffect, useRef } from 'react'
import { useFrame } from '@react-three/fiber'
import {
    Box3,
    type Camera,
    Frustum,
    Group,
    Matrix4,
    Mesh,
    MeshBasicMaterial,
    PlaneGeometry,
    SRGBColorSpace,
    Texture,
    Vector3,
} from 'three'
import type { ProjectMap } from '@/lib/orthophoto'
import { notify } from '@/store/notices'
import { tileProgress } from '@/store/background'
import { useCamera } from '@/store/camera'
import { i18n } from '@/i18n'

type Surface = { path: string; bounds: Box3; position: Vector3; size: Vector3 }
type Resident = { abort: AbortController; mesh?: Mesh<PlaneGeometry, MeshBasicMaterial> }

// Keep the overview beneath every tile. Cancelling a request, leaving the map
// or losing a single tile cannot leave a hole in the 2D drawing surface.
function stream(group: Group, map: ProjectMap, center: Vector3, y: number) {
    const [left, bottom, right, top] = map.bounds
    const surface = (file: string, x: number, y0: number, w: number, h: number): Surface => {
        const position = new Vector3(x + w * 0.5 - center.x, y, -y0 - h * 0.5 - center.z)
        const size = new Vector3(w, 0.05, h)
        return {
            path: map.url + file,
            position,
            size,
            bounds: new Box3().setFromCenterAndSize(position, size),
        }
    }
    const overview = surface(map.file, left, bottom, right - left, top - bottom)
    const tiles = map.tiles.map(({ file, x, y }) => surface(file, x, y, map.tileSize, map.tileSize))
    const resident = new Map<Surface, Resident>()
    const progress = tileProgress('Loading satellite tiles')
    const failed = new Set<Surface>()
    const plane = new PlaneGeometry(1, 1)
    const frustum = new Frustum()
    const pv = new Matrix4()
    const release = (s: Surface, r: Resident) => {
        r.abort.abort()
        if (r.mesh) {
            group.remove(r.mesh)
            const m = r.mesh.material
            if (m.map?.image instanceof ImageBitmap) m.map.image.close()
            m.map?.dispose()
            m.dispose()
        }
        resident.delete(s)
    }

    async function load(s: Surface) {
        const abort = new AbortController()
        const entry: Resident = { abort }
        resident.set(s, entry)
        try {
            const reply = await fetch(s.path, { signal: abort.signal })
            if (!reply.ok) throw Error(reply.statusText)
            const pixels = await createImageBitmap(await reply.blob(), {
                imageOrientation: 'flipY',
            })
            if (abort.signal.aborted) {
                pixels.close()
                return
            }
            const texture = new Texture(pixels)
            texture.flipY = false
            texture.colorSpace = SRGBColorSpace
            texture.needsUpdate = true
            const material = new MeshBasicMaterial({
                map: texture,
                toneMapped: false,
                depthWrite: false,
            })
            const m = new Mesh(plane, material)
            m.name = s.path.split('/').at(-1)!
            m.rotation.x = -Math.PI / 2
            m.position.copy(s.position)
            m.scale.set(s.size.x, s.size.z, 1)
            m.renderOrder = s === overview ? -3 : -2
            entry.mesh = m
            group.add(m)
        } catch {
            if (abort.signal.aborted) return
            resident.delete(s)
            failed.add(s)
            if (s === overview)
                notify('info', i18n.t('Satellite image unavailable. Showing the grid.'))
        }
    }
    const target = new Vector3()
    function update(camera: Camera, height: number) {
        if (!resident.has(overview) && !failed.has(overview)) void load(overview)
        if (!resident.get(overview)?.mesh) {
            progress(0, failed.has(overview) ? 0 : 1)
            return
        }
        // For orthographic cameras projection[5] already includes the zoom.
        const p = camera.projectionMatrix.elements
        const d = Math.abs(camera.position.y - y)
        const metres = (2 * (p[15] ? 1 : d)) / (p[5] * Math.max(1, height))
        const desired = new Set<Surface>([overview])
        // While the street view warms up the map is under an opaque reveal.
        // Do not page in satellite detail for the temporary oblique camera.
        if (!useCamera.getState().street && metres < map.metresPerPixel * 0.53) {
            pv.multiplyMatrices(camera.projectionMatrix, camera.matrixWorldInverse)
            frustum.setFromProjectionMatrix(pv, camera.coordinateSystem)
            camera.getWorldDirection(target)
            target.multiplyScalar(d / Math.max(0.1, -target.y)).add(camera.position)
            const range = (s: Surface) => s.position.distanceToSquared(target)
            for (const t of tiles
                .filter((t) => frustum.intersectsBox(t.bounds) && !failed.has(t))
                .sort((a, b) => range(a) - range(b))
                .slice(0, 12))
                desired.add(t)
        }
        // Keep up to twelve decoded detail tiles. The short camera transition
        // between panels often visits an intermediate zoom level.
        let pending = 0
        let ready = 0
        for (const s of desired) {
            const r = resident.get(s)
            if (!r) continue
            if (!r.mesh) pending++
            else ready++
            resident.delete(s)
            resident.set(s, r)
        }
        let free = 13 - desired.size
        for (const [s, r] of Array.from(resident).reverse()) {
            if (desired.has(s)) continue
            if (free <= 0) release(s, r)
            else {
                if (!r.mesh) pending++
                free--
            }
        }
        for (const t of desired) {
            if (pending >= 3) break
            if (!resident.has(t)) {
                pending++
                void load(t)
            }
        }
        progress(ready, desired.size)
    }
    return {
        update,
        idle: () => progress(0, 0),
        dispose() {
            progress(0, 0)
            for (const [s, r] of resident) release(s, r)
            plane.dispose()
        },
    }
}

export function AerialLayer({ map, center, y, active }: {
    map: ProjectMap
    center: Vector3
    y: number
    active: boolean
}) {
    const group = useRef<Group>(null)
    const layer = useRef<ReturnType<typeof stream> | undefined>(undefined)
    useEffect(() => {
        const instance = stream(group.current!, map, center, y)
        layer.current = instance
        return () => {
            instance.dispose()
            layer.current = undefined
        }
    }, [map, center, y])
    const next = useRef(0)
    useEffect(() => {
        if (!active) layer.current?.idle()
        next.current = 0
    }, [active])
    useFrame(({ camera, size, clock }) => {
        if (!active || clock.elapsedTime < next.current) return
        next.current = clock.elapsedTime + 0.095
        layer.current?.update(camera, size.height)
    })
    return <group name="orthophoto" ref={group} />
}
