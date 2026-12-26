import {
    DoubleSide,
    DynamicDrawUsage,
    InstancedBufferAttribute,
    InstancedMesh,
    PlaneGeometry,
    type Object3D,
} from 'three'
import { MeshBasicNodeMaterial } from 'three/webgpu'
import {
    attribute,
    cameraProjectionMatrix,
    cameraViewMatrix,
    hash,
    mix,
    smoothstep,
    uniform,
    uv,
    varying,
    vec2,
    vec3,
    vec4,
} from 'three/tsl'
import { poolEdge } from './terrain'
import { sky } from './weather'

// Four short fans per car, each with a stable seed. Evaluate water depth at
// the point of tyre contact, not at the (moving) tip of the spray.
const count = 24,
    limit = 48 * 4 * count
export function tireSpray() {
    const geometry = new PlaneGeometry()
    const material = new MeshBasicNodeMaterial({
        transparent: true,
        depthWrite: false,
        side: DoubleSide,
        forceSinglePass: true,
    })
    const mesh = new InstancedMesh(geometry, material, limit)
    mesh.count = 0
    mesh.frustumCulled = false
    mesh.raycast = () => {}
    mesh.renderOrder = 5
    const field = () =>
        new InstancedBufferAttribute(new Float32Array(4 * limit), 4).setUsage(DynamicDrawUsage)
    const wheel = field(),
        motion = field()
    geometry.setAttribute('wheel', wheel)
    geometry.setAttribute('motion', motion)
    const point = attribute('wheel', 'vec4'),
        state = attribute('motion', 'vec4')
    const time = uniform(0),
        wet = uniform(0),
        puddles = uniform(0),
        day = uniform(0)
    // Pack the longitudinal slope into the fractional part of the per-particle seed.
    const seed = point.w.floor().toUint().mul(7)
    const random = (n: number) => hash(seed.add(n))
    const front = state.w.abs().greaterThan(1)
    const speed = state.z.abs()
    const life = front.select(0.29, 0.5).mul(random(0).mul(0.4).add(0.8))
    const t = time.div(life).add(random(1)).fract()
    const dt = t.mul(life)
    const forward = vec3(state.x, point.w.fract().sub(0.5), state.y)
    const outward = vec3(state.y.negate(), 0, state.x).mul(state.w.sign())
    const contact = point.xyz.sub(forward.mul(dt.mul(state.z)))
    const pool = smoothstep(-0.08, 0.08, poolEdge(contact.xz, puddles)).mul(
        smoothstep(0, 0.24, puddles),
    )
    const power = smoothstep(1.2, 15, speed)
    const density = wet.mul(0.54).add(pool.mul(0.86)).mul(power)
    const width = random(2).mul(0.45).add(0.1).add(pool.mul(1.18)).mul(t).mul(power)
    const arc = t.mul(t.oneMinus()).mul(4)
    const lift = front
        .select(arc, t.sqrt())
        .mul(pool.mul(0.61).add(0.34))
        .mul(random(3).add(0.24))
        .mul(power)
    const center = contact
        .add(forward.mul(state.z.mul(dt).mul(0.21)))
        .add(outward.mul(width))
        .add(vec3(0, lift.add(0.05), 0))
    const coord = uv().mul(2).sub(1)
    const radius = random(4).mul(0.19).add(0.11).mul(t.mul(1.4).add(0.48))
    const shape = front.select(vec2(0.07, 0.035), vec2(radius, radius.mul(0.74)))
    const eye = cameraViewMatrix.mul(vec4(center, 1))
    const streak = cameraViewMatrix.mul(vec4(outward.mul(width).add(vec3(0, lift, 0)), 0)).xy
    const sprite = coord.mul(shape).add(streak.mul(coord.y).mul(front.select(0.105, 0.02)))
    material.vertexNode = cameraProjectionMatrix.mul(eye.add(vec4(sprite, 0, 0)))
    const fade = varying(
        density
            .mul(front.select(pool.mul(0.58), 0.129))
            .mul(t.oneMinus())
            .mul(smoothstep(0, 0.08, t))
            .mul(smoothstep(24, 48, eye.z.negate()).oneMinus()),
    )
    material.opacityNode = smoothstep(0.015, 1, coord.dot(coord)).oneMinus().pow(2).mul(fade)
    material.colorNode = mix(vec3(0.17, 0.19, 0.21), vec3(0.72, 0.79, 0.86), day)
    let total = 0
    return {
        mesh,
        begin(seconds: number) {
            mesh.visible = false
            total = 0
            time.value = seconds
            wet.value = sky.road_wetness
            puddles.value = sky.puddle_cover
            day.value = Math.min(1, Math.max(0, (sky.sun_elevation_deg + 6) / 30))
        },
        emit(root: Object3D, id: number, speed: number, length: number, width: number) {
            if (
                total >= limit ||
                Math.abs(speed) < 1.2 ||
                Math.max(wet.value, puddles.value) < 0.04
            )
                return
            const m = root.matrix.elements
            for (let axle = -1; axle <= 1; axle += 2)
                for (let side = -1; side <= 1; side += 2) {
                    const x = length * 0.32 * axle,
                        z = width * 0.43 * side
                    const px = m[12] + m[0] * x + m[8] * z,
                        py = m[13] + m[1] * x + m[9] * z,
                        pz = m[14] + m[2] * x + m[10] * z
                    const base = (id * 4 + (axle + 1) + (side + 1) / 2) * count
                    for (let j = 0; j < count; j++) {
                        wheel.setXYZW(
                            total,
                            px,
                            py,
                            pz,
                            ((base + j) % 65536) + 0.5 + Math.max(-0.49, Math.min(0.49, m[1])),
                        )
                        motion.setXYZW(
                            total++,
                            m[0],
                            m[2],
                            speed,
                            side * (axle * speed > 0 ? 2 : 1),
                        )
                    }
                }
        },
        finish() {
            mesh.visible = total > 0
            mesh.count = total
            if (total) {
                wheel.needsUpdate = true
                motion.needsUpdate = true
            }
        },
        dispose() {
            mesh.dispose()
            geometry.dispose()
            material.dispose()
        },
    }
}
