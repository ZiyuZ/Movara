import { mainOnly, reflectionOnly } from './sceneLod'
import { Box3, type Camera, Frustum, Matrix4, PerspectiveCamera, Sphere, Vector3 } from 'three'

// The reflection pass draws one mirror per frame. Keep the union of all
// three lenses for streaming, animation and shadows throughout the cycle.
export const mirrorSides = [0, -1, 1]
const reflections = new WeakSet<Camera>()
export function mirrorCamera(side: number) {
    const camera = new PerspectiveCamera(side ? 34 : 22, side ? 2 : 4, 0.16, 1400)
    camera.layers.enable(reflectionOnly)
    reflections.add(camera)
    return camera
}
export function isMirror(camera: Camera) {
    return reflections.has(camera)
}
export interface MirrorPose {
    point: Vector3
    yaw: number
    pitch: number
    length: number
    width: number
    height: number
}
const rear = new Vector3(),
    right = new Vector3(),
    aim = new Vector3()
export function aimMirror(camera: PerspectiveCamera, side: number, pose: MirrorPose) {
    const { point, yaw, pitch, length, width, height } = pose
    rear.set(-Math.cos(yaw), Math.tan(pitch), Math.sin(yaw)).normalize()
    right.set(Math.sin(yaw), 0, Math.cos(yaw))
    camera.position
        .copy(point)
        .addScaledVector(rear, side ? -length * 0.17 : length / 2 + 0.15)
        .addScaledVector(right, side * (width / 2 + 0.19))
    camera.position.y += Math.min(2.3, height * (side ? 0.74 : 0.9))
    aim.copy(rear).addScaledVector(right, 0.38 * side)
    aim.y -= side ? 0.15 : 0.072
    camera.lookAt(aim.add(camera.position))
}

class Lens {
    frustum = new Frustum()
    private previous = new Matrix4().multiplyScalar(0)
    private matrix = new Matrix4()
    update(camera: Camera) {
        camera.updateWorldMatrix(true, false)
        this.matrix.multiplyMatrices(camera.projectionMatrix, camera.matrixWorldInverse)
        if (this.previous.equals(this.matrix)) return false
        this.previous.copy(this.matrix)
        this.frustum.setFromProjectionMatrix(
            this.matrix,
            camera.coordinateSystem,
            camera.reversedDepth,
        )
        return true
    }
}

/** World-space visibility shared by all street layers for one rendered frame. */
export class StreetVisibility {
    private primary = new Lens()
    private mirrors = mirrorSides.map((side) => ({
        side,
        camera: mirrorCamera(side),
        lens: new Lens(),
    }))
    private reflected = false
    get rearActive() {
        return this.reflected
    }
    private ball = new Sphere()
    private area = new Box3()
    revision = 0
    eye = new Vector3()

    private pixelScale = 0

    // Project a world-space detail (metres) into the forward image. The
    // nearest point on the bound keeps wide objects sharp during fly-bys.
    detail(bounds: Sphere, feature: number, held: boolean) {
        const reach = this.pixelScale * feature * (held ? 1.25 : 1)
        return bounds.center.distanceToSquared(this.eye) <= (bounds.radius + reach) ** 2
    }

    carReach(driving: boolean) {
        return Math.max(driving ? 155 : 100, Math.min(driving ? 220 : 175, this.pixelScale * .15))
    }

    update(camera: Camera, pose?: MirrorPose, height = 1080, driving = false) {
        camera.layers.enable(mainOnly)
        const scale = height * Math.abs(camera.projectionMatrix.elements[5]) / (driving ? 1.6 : 2.4)
        if (scale !== this.pixelScale) this.revision++
        this.pixelScale = scale
        let changed = this.primary.update(camera) || !!pose !== this.reflected
        this.eye.copy(camera.position)
        this.reflected = !!pose
        if (pose) {
            for (const m of this.mirrors) {
                aimMirror(m.camera, m.side, pose)
                if (m.lens.update(m.camera)) changed = true
            }
        }
        if (changed) this.revision++
        return this
    }
    inFront(point: Vector3, radius: number) {
        return this.primary.frustum.intersectsSphere(this.ball.set(point, radius))
    }
    sees(point: Vector3, radius: number) {
        if (this.inFront(point, radius)) return true
        if (!this.reflected || point.distanceToSquared(this.eye) > (620 + radius) ** 2) return false
        for (const m of this.mirrors) if (m.lens.frustum.intersectsSphere(this.ball)) return true
        return false
    }
    intersects(box: Box3) {
        return this.primary.frustum.intersectsBox(box) || this.inMirrors(box)
    }
    private inMirrors(box: Box3, range = 620) {
        // At mirror resolution (112 rows), a metre is below half a
        // pixel here. Keep landmarks in the unrestricted scene pass.
        if (!this.reflected || box.distanceToPoint(this.eye) > range) return false
        for (const m of this.mirrors) if (m.lens.frustum.intersectsBox(box)) return true
        return false
    }
    /** Bit 0 selects the primary lens. Bit 1 selects the shared rear pass. */
    lenses(box: Box3, rearRange?: number) {
        return Number(this.primary.frustum.intersectsBox(box)) |
            (this.inMirrors(box, rearRange) ? 2 : 0)
    }
    // XY project bounds have a flipped Z axis in Three. Conservative height
    // and edge margins cover bridges, underground platforms and long props.
    tile(bounds: readonly number[], center: Vector3) {
        const [a, b, c, d] = bounds
        this.area.min.set(a - center.x - 36, -48 - center.y, -d - center.z - 36)
        this.area.max.set(c - center.x + 36, 180 - center.y, -b - center.z + 36)
        return this.intersects(this.area)
    }
}
