import {
    BufferAttribute,
    BufferGeometry,
    DoubleSide,
    Matrix4,
    Mesh,
    MeshBasicMaterial,
    type Object3D,
    Vector3,
} from 'three'
import { shadowOnly } from './daylight'
import { slots } from './vehicleDoors'
import type { MeshReduction } from './meshReduction'
import type { DoorState } from '@/generated'

const steeringAxle = 1 << slots.length

function jointOf(mesh: Mesh, root: Object3D) {
    for (let node: Object3D | null = mesh; node && node !== root; node = node.parent) {
        const door = node.userData.movaraDoor
        const slot = door ? slots.indexOf(door.slot) : -1
        if (slot >= 0) return 1 << slot
        if (/^Wheel_Front_(Left|Right)$/.test(node.name)) return steeringAxle
    }
    return 0
}

// Keep the source hierarchy and materials intact for editing and street views.
// For the opaque parts of a closed vehicle the sun sees one rigid assembly.
// Flatten only triangle positions, once per GLB, before cloning any actors.
export function vehicleShadow(source: Object3D) {
    source.updateMatrixWorld(true)
    const parts: Mesh[] = []
    let vertices = 0,
        elements = 0
    source.traverseVisible((o) => {
        if (!(o instanceof Mesh) || !o.castShadow) return
        parts.push(o)
        const g: BufferGeometry = o.geometry
        vertices += g.attributes.position.count
        elements += g.index?.count ?? g.attributes.position.count
    })
    if (parts.length < 2) return
    const positions = new Float32Array(vertices * 3)
    const joints = new Uint8Array(vertices)
    let available = 0
    const indices = vertices < 65536 ? new Uint16Array(elements) : new Uint32Array(elements)
    const inverse = source.matrixWorld.clone().invert()
    const local = new Matrix4()
    const point = new Vector3()
    let offset = 0,
        first = 0
    for (const part of parts) {
        const g: BufferGeometry = part.geometry
        const p = g.attributes.position
        const joint = jointOf(part, source)
        available |= joint
        joints.fill(joint, offset, offset + p.count)
        local.multiplyMatrices(inverse, part.matrixWorld)
        for (let i = 0; i < p.count; i++) {
            point
                .fromBufferAttribute(p, i)
                .applyMatrix4(local)
                .toArray(positions, 3 * (i + offset))
        }
        const n = g.index?.count ?? p.count
        for (let i = 0; i < n; i++) indices[first++] = offset + (g.index ? g.index.getX(i) : i)
        offset += p.count
    }
    const geometry = new BufferGeometry()
    geometry.setAttribute('position', new BufferAttribute(positions, 3))
    geometry.setIndex(new BufferAttribute(indices, 1))
    // Keep the rigid chassis in a single shadow draw, even when a passenger
    // opens a door. Each joint combination shares one index buffer across all
    // cars of this type. The position buffer is identical for every variant.
    const variants = new Map<number, BufferGeometry>([[0, geometry]])
    let length = indices.length
    function omit(g: BufferGeometry, moving: number) {
        const target = g.index!
        let n = 0
        for (let i = 0; i < length; i += 3) {
            const a = indices[i], b = indices[i + 1], c = indices[i + 2]
            if ((joints[a] | joints[b] | joints[c]) & moving) continue
            target.array[n++] = a
            target.array[n++] = b
            target.array[n++] = c
        }
        target.clearUpdateRanges()
        target.addUpdateRange(0, n)
        target.needsUpdate = true
        g.setDrawRange(0, n)
    }
    function rigid(moving: number) {
        const shared = variants.get(moving)
        if (shared) return shared
        const g = new BufferGeometry()
        g.setAttribute('position', geometry.attributes.position)
        g.setIndex(new BufferAttribute(indices.slice(0, length), 1))
        omit(g, moving)
        variants.set(moving, g)
        return g
    }
    const material = new MeshBasicMaterial({ side: DoubleSide })
    const template = new Mesh(geometry, material)
    template.name = 'Vehicle shadow'
    template.layers.set(shadowOnly)
    template.castShadow = true
    let disposed = false
    let simplified = false
    return {
        get bytes() {
            let total = joints.byteLength + 2 * positions.byteLength
            for (const g of variants.values()) total += 2 * g.index!.array.byteLength
            return total
        },
        simplify(reducer: Pick<MeshReduction, 'request'>) {
            if (simplified || indices.length < 18_000) return
            reducer.request({ index: new Uint32Array(indices), positions: positions.slice() }, ([out]) => {
                if (disposed || !out?.length || out.length >= indices.length) return
                // All current and future instances share this draw range.
                // Reuse the original GPU binding if it was already uploaded.
                simplified = true
                indices.set(out)
                length = out.length
                const index = geometry.index!
                index.clearUpdateRanges()
                index.addUpdateRange(0, out.length)
                index.needsUpdate = true
                geometry.setDrawRange(0, out.length)
                for (const [mask, g] of variants) if (mask) omit(g, mask)
            })
        },
        bind(body: Object3D) {
            const panels: [Mesh, number][] = []
            body.traverseVisible((o) => {
                if (o instanceof Mesh && o.castShadow) {
                    panels.push([o, jointOf(o, body)])
                    o.castShadow = false
                }
            })
            const shell = template.clone()
            body.add(shell)
            let previous = 0
            return (doors: DoorState | undefined, steering: number, distanceSq: number) => {
                let moving = distanceSq < 18 ** 2 && Math.abs(steering) > 0.1 ? steeringAxle : 0
                if (doors) {
                    for (let i = 0; i < slots.length; i++) if (doors.fraction[i] > 0) moving |= 1 << i
                }
                if (moving === previous) return
                previous = moving
                // An unrecognised rig falls back to the original articulated model.
                shell.visible = (moving & ~available) === 0
                if (shell.visible) shell.geometry = rigid(moving)
                for (const [mesh, joint] of panels) mesh.castShadow = !shell.visible || !!(moving & joint)
            }
        },
        dispose() {
            disposed = true
            for (const g of variants.values()) g.dispose()
            variants.clear()
            material.dispose()
        },
    }
}
