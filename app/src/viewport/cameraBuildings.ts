import { Box3, Ray, Vector3 } from 'three'
import type { Building } from './skyVisibility'

// All positions are in the recentered Three.js frame. Only building volumes
// obstruct a camera. Using a bounding box for a merged mesh would also close
// streets, underpasses and the gaps between separate buildings.
export function cameraBuildings(buildings: Building[], ground: number) {
    const pad = 0.55
    const boxes = buildings.map(({ x, z, w, d, a, height, base = 0 }) => {
        const u = w / 2 + pad
        const v = d / 2 + pad
        return {
            x,
            z,
            c: Math.cos(a),
            s: Math.sin(a),
            reach: Math.hypot(u, v),
            bounds: new Box3(
                new Vector3(-u, ground + base - 0.08, -v),
                new Vector3(u, ground + height + pad, v),
            ),
        }
    })
    const ray = new Ray()
    const hit = new Vector3()
    const direction = new Vector3()
    const normal = new Vector3()
    const from = new Vector3()
    const step = new Vector3()

    // Distance to the first facade along a movement. A camera already inside
    // uses the exit face instead, including the case of overlapping footprints.
    function trace(p: Vector3, d: Vector3, length: number, inside: boolean) {
        let nearest = Infinity
        for (const { x, z, c, s, reach, bounds } of boxes) {
            const dx = p.x - x,
                dz = p.z - z
            if (
                Math.abs(dx) > reach + length ||
                Math.abs(dz) > reach + length ||
                p.y > bounds.max.y + length ||
                p.y < bounds.min.y - length
            )
                continue
            ray.origin.set(dx * c - dz * s, p.y, dx * s + dz * c)
            if (bounds.containsPoint(ray.origin) !== inside) continue
            ray.direction.set(d.x * c - d.z * s, d.y, d.x * s + d.z * c)
            if (!ray.intersectBox(bounds, hit)) continue
            const dist = ray.origin.distanceTo(hit)
            if (dist >= nearest || (!inside && dist > length)) continue
            nearest = dist
            if (Math.abs(hit.y - bounds.max.y) < 1e-5 || Math.abs(hit.y - bounds.min.y) < 1e-5)
                normal.set(0, 1, 0)
            else if (Math.abs(Math.abs(hit.x) - bounds.max.x) < 1e-5) normal.set(c, 0, -s)
            else normal.set(s, 0, c)
        }
        return nearest
    }

    function orbit(eye: Vector3, target: Vector3, chase = false) {
        direction.subVectors(eye, target)
        const length = direction.length()
        if (length < 1e-6) return
        direction.divideScalar(length)
        if (chase) {
            const limit = trace(target, direction, length, false)
            if (limit < length && limit > 0.05)
                eye.copy(target).addScaledVector(direction, limit - 0.01)
        }
        direction.negate()
        for (let count = 0; count < 8; count++) {
            let exit = trace(eye, direction, 0, true)
            if (!Number.isFinite(exit)) return
            // Looking down from inside a roof must not jump under the ground.
            if (eye.y + exit * direction.y <= ground || exit >= length) {
                direction.set(0, 1, 0)
                exit = trace(eye, direction, 0, true)
            }
            eye.addScaledVector(direction, exit + 0.01)
        }
    }

    function move(eye: Vector3, offset: Vector3) {
        step.copy(offset)
        for (let count = 0; count < 3; count++) {
            const distance = step.length()
            if (distance < 1e-6) break
            direction.copy(step).divideScalar(distance)
            const limit = trace(eye, direction, distance, false)
            if (!Number.isFinite(limit)) {
                eye.add(step)
                break
            }
            // Keep the tangential component for sliding along a wall or roof.
            const travel = Math.max(0, limit - 0.01)
            eye.addScaledVector(direction, travel)
            step.addScaledVector(direction, -travel).projectOnPlane(normal)
        }
        from.copy(eye).add(offset)
        orbit(eye, from)
    }
    return { orbit, move }
}
export type CameraBuildings = ReturnType<typeof cameraBuildings>
