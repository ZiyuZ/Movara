import { Box3, MathUtils, Ray, Vector3 } from 'three'
import type { Building } from './skyVisibility'

// All positions are in the recentered Three.js frame. Only building volumes
// obstruct a camera. Using a bounding box for a merged mesh would also close
// streets, underpasses and the gaps between separate buildings.
export function cameraBuildings(buildings: Building[], ground: number, skyline?: Float32Array) {
    const pad = 0.55
    function box({ x, z, w, d, a, height, base = 0 }: Building) {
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
    }
    const boxes = buildings.map(box)
    // The outer skyline is a batch of axis-aligned unit cubes. Keep it out
    // of the much smaller lighting probe grid used for the inner streets.
    if (skyline) {
        for (let i = 0; i < skyline.length; i += 16) {
            boxes.push(box({
                x: skyline[i + 12], z: skyline[i + 14], a: 0,
                w: skyline[i], d: skyline[i + 10], height: skyline[i + 5],
            }))
        }
    }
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
        const x1 = p.x + d.x * length
        const z1 = p.z + d.z * length
        const y1 = p.y + d.y * length
        const left = Math.min(p.x, x1), right = Math.max(p.x, x1)
        const front = Math.min(p.z, z1), back = Math.max(p.z, z1)
        const low = Math.min(p.y, y1), high = Math.max(p.y, y1)
        for (const { x, z, c, s, reach, bounds } of boxes) {
            if (
                x < left - reach || x > right + reach ||
                z < front - reach || z > back + reach ||
                low > bounds.max.y || high < bounds.min.y
            )
                continue
            const dx = p.x - x,
                dz = p.z - z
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

    let radius = Infinity
    let overview = false
    function reset() {
        overview = false
        radius = Infinity
    }
    function orbit(eye: Vector3, target: Vector3, protectView: boolean | 'free' = false, dt = 0) {
        direction.subVectors(eye, target)
        const length = direction.length()
        if (length < 1e-6) return
        direction.divideScalar(length)
        // Judge intent from the requested orbit, never the shortened render radius.
        // A block in the middle of a wide shot is part of the view.
        overview = protectView === 'free' && length >= (overview ? 60 : 80)
        if (protectView && !overview) {
            // Pull in immediately, even if one frame crosses an entire block.
            // Only damp the return, never the clearance against the wall.
            const limit = trace(target, direction, length, false)
            const safe = Math.min(length, Math.max(0.001, limit - 0.01))
            radius = dt > 0 && radius < safe
                ? MathUtils.damp(radius, safe, 10, Math.min(dt, 0.1))
                : safe
            if (safe - radius < 0.01) radius = safe
            if (radius < length) {
                const floor = Math.min(eye.y, ground + 0.85)
                eye.copy(target).addScaledVector(direction, radius)
                eye.y = Math.max(eye.y, floor)
                direction.subVectors(eye, target).normalize()
            } else radius = Infinity
        } else radius = Infinity
        // If an overview eye actually enters a tower, back out along the same
        // sightline instead of pulling the camera through the block.
        if (!overview) direction.negate()
        for (let count = 0; count < 8; count++) {
            let exit = trace(eye, direction, 0, true)
            if (!Number.isFinite(exit)) return
            // Looking down from inside a roof must not jump under the ground.
            if (eye.y + exit * direction.y <= ground || (!overview && exit >= length)) {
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
    return { orbit, move, reset }
}
export type CameraBuildings = ReturnType<typeof cameraBuildings>
