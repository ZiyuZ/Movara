import {
    BufferGeometry,
    type Object3D,
    SkinnedMesh,
    Uint16BufferAttribute,
    Uint32BufferAttribute,
} from 'three'
import type { Reduction } from './personDetail.worker'

// A passenger behind glass can use a simpler silhouette at a closer range.
// Two thresholds per switch avoid rapid swaps as a vehicle comes to a stop.
export function personLevel(distanceSq: number, previous: number, enclosed: boolean) {
    const d = enclosed ? distanceSq * 4 : distanceSq
    if (d > (previous === 2 ? 49 : 57) ** 2) return 2
    return Number(d > (previous ? 21 : 26) ** 2)
}

export function shareVertices(source: BufferGeometry, reduced: Uint32Array) {
    const geometry = new BufferGeometry()
    for (const [name, a] of Object.entries(source.attributes)) geometry.setAttribute(name, a)
    const Index =
        source.attributes.position.count < 65536 ? Uint16BufferAttribute : Uint32BufferAttribute
    geometry.setIndex(new Index(reduced, 1))
    geometry.boundingBox = source.boundingBox
    geometry.boundingSphere = source.boundingSphere
    return geometry
}

type Rig = { mesh: SkinnedMesh; levels: BufferGeometry[] }
export class PersonDetail {
    private worker?: Worker
    private levels = new Map<BufferGeometry, BufferGeometry[]>()
    private pending = new Map<number, BufferGeometry[]>()
    private serial = 0
    private failed = false

    prepare(scene: Object3D) {
        if (this.failed) return
        scene.traverse((mesh) => {
            if (!(mesh instanceof SkinnedMesh)) return
            const g = mesh.geometry
            const { position, normal, uv } = g.attributes
            if (
                !g.index ||
                g.index.count < 18000 ||
                !position ||
                !normal ||
                !uv ||
                g.groups.length ||
                Object.keys(g.morphAttributes).length ||
                this.levels.has(g)
            )
                return
            const positions = new Float32Array(position.count * 3)
            const attributes = new Float32Array(position.count * 5)
            for (let i = 0; i < position.count; i++) {
                positions[i * 3] = position.getX(i)
                positions[i * 3 + 1] = position.getY(i)
                positions[i * 3 + 2] = position.getZ(i)
                attributes[i * 5] = uv.getX(i)
                attributes[i * 5 + 1] = uv.getY(i)
                attributes[i * 5 + 2] = normal.getX(i)
                attributes[i * 5 + 3] = normal.getY(i)
                attributes[i * 5 + 4] = normal.getZ(i)
            }
            const index = new Uint32Array(g.index.array)
            const id = ++this.serial
            const list = [g]
            this.levels.set(g, list)
            this.pending.set(id, list)
            try {
                if (!this.worker) {
                    this.worker = new Worker(new URL('./personDetail.worker.ts', import.meta.url), {
                        type: 'module',
                    })
                    this.worker.onmessage = ({
                        data,
                    }: MessageEvent<{ id: number; levels: Uint32Array[] }>) => {
                        const slots = this.pending.get(data.id)
                        if (!slots) return
                        this.pending.delete(data.id)
                        for (const indices of data.levels) {
                            if (indices.length) slots.push(shareVertices(slots[0], indices))
                        }
                    }
                    this.worker.onerror = () => this.disable()
                }
                this.worker.postMessage({ id, index, positions, attributes } satisfies Reduction, [
                    index.buffer,
                    positions.buffer,
                    attributes.buffer,
                ])
            } catch {
                // Geometry reduction is optional. Always keep the original mesh usable.
                this.disable()
            }
        })
    }

    bind(actor: Object3D, enclosed = false) {
        const parts: Rig[] = []
        actor.traverse((mesh) => {
            if (!(mesh instanceof SkinnedMesh)) return
            const levels = this.levels.get(mesh.geometry)
            if (levels) parts.push({ mesh, levels })
        })
        if (!parts.length) return
        let previous = 0
        return (distanceSq: number) => {
            previous = personLevel(distanceSq, previous, enclosed)
            for (const { mesh, levels } of parts) mesh.geometry = levels[previous] ?? levels[0]
        }
    }

    private disable() {
        this.worker?.terminate()
        this.worker = undefined
        this.pending.clear()
        this.failed = true
    }
    dispose() {
        this.disable()
        for (const levels of this.levels.values()) {
            for (const geometry of levels.slice(1)) geometry.dispose()
        }
        this.levels.clear()
    }
}
