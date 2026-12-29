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
import type { MeshReduction } from './meshReduction'
import type { DoorState } from '@/generated'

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
    const indices = vertices < 65536 ? new Uint16Array(elements) : new Uint32Array(elements)
    const inverse = source.matrixWorld.clone().invert()
    const local = new Matrix4()
    const point = new Vector3()
    let offset = 0,
        first = 0
    for (const part of parts) {
        const g: BufferGeometry = part.geometry
        const p = g.attributes.position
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
    const material = new MeshBasicMaterial({ side: DoubleSide })
    const template = new Mesh(geometry, material)
    template.name = 'Vehicle shadow'
    template.layers.set(shadowOnly)
    template.castShadow = true
    let disposed = false
    return {
        simplify(reducer: Pick<MeshReduction, 'request'>) {
            if (indices.length < 18_000) return
            reducer.request({ index: new Uint32Array(indices), positions: positions.slice() }, ([out]) => {
                if (disposed || !out?.length || out.length >= indices.length) return
                // All current and future instances share this draw range.
                // Reuse the original GPU binding if it was already uploaded.
                indices.set(out)
                const index = geometry.index!
                index.clearUpdateRanges()
                index.addUpdateRange(0, out.length)
                index.needsUpdate = true
                geometry.setDrawRange(0, out.length)
            })
        },
        bind(body: Object3D) {
            const panels: Mesh[] = []
            body.traverseVisible((o) => {
                if (o instanceof Mesh && o.castShadow) {
                    panels.push(o)
                    o.castShadow = false
                }
            })
            const shell = template.clone()
            body.add(shell)
            return (doors: DoorState | undefined, steering: number, distanceSq: number) => {
                // Articulated leaves and the turned front tires at close range
                // cast from their actual transformed parts until they straighten.
                const moving =
                    !!doors?.fraction.some((f) => f > 0) ||
                    (distanceSq < 18 ** 2 && Math.abs(steering) > 0.1)
                if (shell.visible === !moving) return
                shell.visible = !moving
                for (const mesh of panels) mesh.castShadow = moving
            }
        },
        dispose() {
            disposed = true
            geometry.dispose()
            material.dispose()
        },
    }
}
