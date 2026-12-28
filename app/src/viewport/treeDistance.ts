import { BufferGeometry, CylinderGeometry, Float32BufferAttribute, Vector3 } from 'three'

// Trees supplied by build/trees have one indexed quad per spray. Keep the
// same leaf map, normals and crown silhouette for a distant row of trees.
// Select one spray per stratum, enlarging each about its centre, so that
// crown density stays similar at the transition.
export function distantTree(cards: BufferGeometry, limit = 36) {
    const p = cards.getAttribute('position')
    const n = cards.getAttribute('normal')
    const uv = cards.getAttribute('uv')
    const leaves = new BufferGeometry()
    const pos: number[] = [],
        normals: number[] = [],
        uvs: number[] = [],
        index: number[] = []
    const count = Math.floor(p.count / 4)
    const samples = Math.min(count, limit)
    const grow = Math.min(3.6, Math.sqrt(count / Math.max(1, samples)))
    const a = new Vector3(),
        mid = new Vector3()
    for (let i = 0; i < samples; i++) {
        const first = 4 * Math.floor(((i + 0.5) * count) / samples)
        mid.fromBufferAttribute(p, first).lerp(a.fromBufferAttribute(p, first + 2), 0.5)
        for (let j = first; j < first + 4; j++) {
            a.fromBufferAttribute(p, j).sub(mid).multiplyScalar(grow).add(mid)
            pos.push(a.x, Math.max(0.31, Math.min(a.y, 1.05)), a.z)
            normals.push(n.getX(j), n.getY(j), n.getZ(j))
            uvs.push(uv.getX(j), uv.getY(j))
        }
        const k = i * 4
        index.push(k, k + 1, k + 2, k, k + 2, k + 3)
    }
    leaves.setIndex(index)
    leaves.setAttribute('position', new Float32BufferAttribute(pos, 3))
    leaves.setAttribute('normal', new Float32BufferAttribute(normals, 3))
    leaves.setAttribute('uv', new Float32BufferAttribute(uvs, 2))
    const trunk = new CylinderGeometry(0.03, 0.056, 0.68, 5, 1, true).translate(0, 0.34, 0)
    return { leaves, trunk }
}

export function treeLevel(distanceSq: number, previous: number, large: boolean) {
    if (!large) return Number(distanceSq > (previous ? 82 : 95) ** 2)
    if (distanceSq > (previous === 3 ? 620 : 700) ** 2) return 3
    if (distanceSq > (previous >= 2 ? 162 : 194) ** 2) return 2
    return Number(distanceSq > (previous ? 55 : 65) ** 2)
}
