import { MathUtils, Vector3, Vector4, type Camera, type Object3D } from 'three'
import type { Node } from 'three/webgpu'
import {
    Fn,
    If,
    cameraViewMatrix,
    normalViewGeometry,
    smoothstep,
    positionView,
    positionViewDirection,
    uniform,
    vec3,
    vec4,
} from 'three/tsl'

// Keep only the three closest visible pairs. Signed power distinguishes the
// white lamps from the red ones without a colour texture or more spotlights.
export function wetLights() {
    const lampPair = () => ({
        rank: Infinity,
        lamps: [uniform(new Vector4(0, 0, 0, 0)), uniform(new Vector4(0, 0, 0, 0))],
    })
    const pairs = Array.from({ length: 3 }, lampPair)
    // A shop window can show headlights coming up behind the viewer.
    // Give those a separate slot so they cannot evict a road reflection.
    const behind = lampPair()
    const panes = [...pairs, behind]
    const enabled = uniform(0)
    const local = new Vector3()
    const localAxis = new Vector3()
    const ahead = new Vector3()
    const front = new Vector3(0.5, 0.466, 0.285)
    const tail = new Vector3(-0.49, 0.48, 0.35)
    function reset(camera: Camera) {
        camera.getWorldDirection(ahead)
        enabled.value = 0
        for (const pair of panes) {
            pair.rank = Infinity
            for (const lamp of pair.lamps) lamp.value.w = 0
        }
    }
    function offer(
        root: Object3D,
        eye: Vector3,
        length: number,
        width: number,
        height: number,
        brake: boolean,
        lowBeam: boolean,
        beam = front,
        rear = tail,
    ) {
        if (!lowBeam && !brake) return
        local.subVectors(eye, root.position)
        const rearward = local.dot(ahead) > 0
        const distance = local.length()
        const facing =
            local.dot(localAxis.setFromMatrixColumn(root.matrix, 0)) / Math.max(distance, 0.01)
        if (facing > 0 && !lowBeam) return
        const fade =
            MathUtils.smoothstep(Math.abs(facing), 0.2, 0.82) *
            (1 - MathUtils.smoothstep(distance, 27, 48))
        if (!fade) return
        const rank = distance / fade
        let pair = behind
        if (!rearward) {
            pair = pairs[0]
            for (const p of pairs) if (p.rank > pair.rank) pair = p
        }
        if (rank >= pair.rank) return
        pair.rank = rank
        const point = facing > 0 ? beam : rear
        const power = fade * (facing > 0 ? 2.3 : brake ? -3.1 : -0.68)
        for (let i = 0; i < 2; i++) {
            local
                .set(point.x * length, point.y * height, point.z * width * (i ? 1 : -1))
                .applyMatrix4(root.matrix)
            pair.lamps[i].value.set(local.x, local.y, local.z, power)
        }
        enabled.value = 1
    }
    function highlight(normal: Node<'vec3'>, film: Node<'float'>, glass = false) {
        return Fn(() => {
            const result = vec3(0).toVar()
            If(enabled.greaterThan(0).and(film.greaterThan(0.001)), () => {
                // Evaluate a rough specular lobe against the same perturbed
                // normal as the asphalt. Grazing angles stretch it down the lane.
                const ray = positionViewDirection.negate().reflect(normal)
                for (const pair of glass ? panes : pairs)
                    for (const lamp of pair.lamps) {
                        const delta = cameraViewMatrix.mul(vec4(lamp.xyz, 1)).xyz.sub(positionView)
                        const d2 = delta.dot(delta).max(0.04)
                        const error = ray.dot(delta).div(d2.sqrt()).saturate().oneMinus()
                        const tint = lamp.w.greaterThan(0)
                            .select(vec3(0.83, 0.91, 1), vec3(1, 0.018, 0.005))
                        // Glazing reflects nearby pairs on dry nights too. Use
                        // the actual plane, not the horizontal road's deck test.
                        if (glass) {
                            const lobe = error.mul(1800).add(1).pow(-2)
                            const near = smoothstep(14, 32, d2.sqrt()).oneMinus()
                            result.addAssign(tint.mul(lamp.w.abs()).mul(lobe).mul(near))
                            continue
                        }
                        // Reject lamps on a different deck, measuring height
                        // against this fragment's tangent plane rather than world Y.
                        const height = delta.dot(normalViewGeometry)
                        const sameDeck = smoothstep(0, 0.28, height).mul(
                            smoothstep(1.6, 2.7, height).oneMinus(),
                        )
                        const lobe = error.mul(film.mul(560).add(130)).add(1).pow(-2).mul(sameDeck)
                        result.addAssign(tint.mul(lamp.w.abs()).mul(lobe).div(d2.mul(0.018).add(1)))
                    }
            })
            return result.mul(film)
        })()
    }
    return { reset, offer, highlight }
}
export type WetLights = ReturnType<typeof wetLights>
