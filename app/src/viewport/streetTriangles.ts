import { Box3, BufferAttribute, BufferGeometry, type Camera, type Matrix4, type Mesh, Vector3 } from 'three'
import { isMirror, type StreetVisibility } from './streetVisibility'

export interface StreetTriangles {
    positions: Float32Array
    colors: Float32Array
    paving?: Float32Array
    widths?: Float32Array
    indices?: Uint32Array
}

// The authoring batch is a triangle soup also used by the 2D map. Weld the
// street copy only. An exact comparison after the position hash protects
// kerb normals, paving coordinates, tyre tracks and colour discontinuities.
function weld(source: StreetTriangles) {
    const { positions: pos, colors, paving, widths } = source
    const count = pos.length / 3
    const corners = new Uint32Array(count)
    const vertices = new Uint32Array(count)
    const normal = new Float32Array(pos.length)
    const slots = new Uint32Array(1 << 16)
    const a = new Vector3(),
        b = new Vector3(),
        n = new Vector3()
    const same = (v: Float32Array, p: number, q: number) =>
        v[p] === v[q] && v[p + 1] === v[q + 1] && v[p + 2] === v[q + 2]
    let used = 0
    for (let i = 0; i < count; i++) {
        const p = i * 3
        if (i % 3 === 0) {
            a.fromArray(pos, p)
            b.fromArray(pos, p + 3).sub(a)
            n.fromArray(pos, p + 6)
                .sub(a)
                .cross(b)
                .negate()
                .normalize()
        }
        const id =
            (Math.imul(pos[p] * 100, 73856093) ^
                Math.imul(pos[p + 1] * 100, 19349663) ^
                Math.imul(pos[p + 2] * 100, 83492791)) &
            65535
        const at = slots[id] - 1
        if (at >= 0) {
            const j = vertices[at],
                q = j * 3
            if (
                same(pos, p, q) &&
                same(colors, p, q) &&
                (!paving || same(paving, p, q)) &&
                (!widths ||
                    (widths[i * 2] === widths[j * 2] && widths[i * 2 + 1] === widths[j * 2 + 1])) &&
                Math.abs(normal[at * 3] - n.x) < 1e-5 &&
                Math.abs(normal[at * 3 + 1] - n.y) < 1e-5 &&
                Math.abs(normal[at * 3 + 2] - n.z) < 1e-5
            ) {
                corners[i] = at
                continue
            }
        }
        n.toArray(normal, used * 3)
        vertices[used] = i
        corners[i] = used++
        slots[id] = used
    }
    const copy = (src: Float32Array, size: number) => {
        const dst = new Float32Array(used * size)
        for (let i = 0; i < used; i++) {
            const off = vertices[i] * size
            for (let j = 0; j < size; j++) dst[i * size + j] = src[off + j]
        }
        return dst
    }
    return {
        positions: copy(pos, 3),
        colors: copy(colors, 3),
        normals: normal.slice(0, used * 3),
        paving: paving && copy(paving, 3),
        widths: widths && copy(widths, 2),
        indices: corners,
    }
}

type Cell = { bounds: Box3; first: number; end: number; mask: number }

// Keep one draw call per opaque material. Moving the camera changes a compact
// index list rather than the vertex buffers, and only on a cell transition.
export function streetTriangles(source: StreetTriangles, pad = 8, cellSize = 132) {
    const geometry = new BufferGeometry()
    const indexed = source.indices
    const data = indexed ? { ...source, indices: indexed, normals: undefined } : weld(source)
    const { positions, indices, colors, normals, paving, widths } = data
    geometry.setAttribute('position', new BufferAttribute(positions, 3))
    geometry.setAttribute('color', new BufferAttribute(colors, 3))
    if (paving) geometry.setAttribute('paving', new BufferAttribute(paving, 3))
    if (widths) geometry.setAttribute('lane', new BufferAttribute(widths, 2))
    if (normals) geometry.setAttribute('normal', new BufferAttribute(normals, 3))
    if (indices.length < 18_000) {
        geometry.setIndex(new BufferAttribute(indices, 1))
        return { geometry, update: undefined, bind: undefined, range: undefined }
    }

    return { geometry, ...spatialIndex(geometry, positions, indices, pad, cellSize) }
}

// Lay out front-only, shared and rear-only triangles consecutively. Both
// cameras use one vertex and index buffer, with overlapping draw ranges.
// Keep the union for shadow passes and between draws (including raycasts).
export function spatialIndex(
    geometry: BufferGeometry,
    positions: Float32Array,
    indices: Uint16Array | Uint32Array,
    pad: number,
    cellSize: number,
    world?: Matrix4,
    rearRange?: number,
) {
    const groups = new Map<number, Cell>()
    const point = new Vector3()
    // GLB detail can arrive Z-up, rotated or scaled. Partition in ground
    // metres even when the source mesh stores its height in local Z.
    function key(vertex: number) {
        point.fromArray(positions, vertex * 3)
        if (world) point.applyMatrix4(world)
        return Math.floor(point.x / cellSize) * 1_048_576 + Math.floor(point.z / cellSize)
    }
    for (let i = 0; i < indices.length; i += 3) {
        const id = key(indices[i])
        let group = groups.get(id)
        if (!group) {
            group = { bounds: new Box3(), first: 0, end: 0, mask: -1 }
            groups.set(id, group)
        }
        // Use all corners, including long triangles spanning a tile boundary.
        for (let j = i; j < i + 3; j++) {
            group.bounds.expandByPoint(point.fromArray(positions, indices[j] * 3))
        }
        group.end += 3
    }
    let offset = 0
    for (const cell of groups.values()) {
        if (world) cell.bounds.applyMatrix4(world)
        cell.bounds.expandByScalar(pad)
        cell.first = offset
        offset += cell.end
        cell.end = cell.first
    }
    const sorted = indices instanceof Uint16Array
        ? new Uint16Array(indices.length)
        : new Uint32Array(indices.length)
    for (let i = 0; i < indices.length; i += 3) {
        const cell = groups.get(key(indices[i]))!
        sorted[cell.end++] = indices[i]
        sorted[cell.end++] = indices[i + 1]
        sorted[cell.end++] = indices[i + 2]
    }
    // DynamicDrawUsage would re-upload the full index buffer every
    // WebGPU frame, even with a stationary camera. Update by version.
    const live = new BufferAttribute(sorted.slice(), 1)
    geometry.setIndex(live)
    let last = -1, rearStart = 0, frontEnd = indices.length, total = indices.length
    function range(camera?: Camera) {
        if (camera && isMirror(camera)) geometry.setDrawRange(rearStart, total - rearStart)
        else if (camera?.type === 'PerspectiveCamera') geometry.setDrawRange(0, frontEnd)
        else geometry.setDrawRange(0, total)
    }
    function bind(mesh: Mesh) {
        const before = mesh.onBeforeRender
        const after = mesh.onAfterRender
        mesh.onBeforeRender = function (...args) {
            before.apply(this, args)
            range(args[2])
        }
        mesh.onAfterRender = function (...args) {
            range()
            after.apply(this, args)
        }
        return () => {
            mesh.onBeforeRender = before
            mesh.onAfterRender = after
            range()
        }
    }
    function update(views: StreetVisibility) {
        if (!views.revision || views.revision === last) return
        last = views.revision
        let changed = false
        for (const cell of groups.values()) {
            const mask = views.lenses(cell.bounds, rearRange)
            if (mask !== cell.mask) changed = true
            cell.mask = mask
        }
        if (!changed) return
        total = 0
        for (const mask of [1, 3, 2]) {
            for (const cell of groups.values()) {
                if (cell.mask !== mask) continue
                live.array.set(sorted.subarray(cell.first, cell.end), total)
                total += cell.end - cell.first
            }
            if (mask === 1) rearStart = total
            if (mask === 3) frontEnd = total
        }
        range()
        if (total) {
            live.clearUpdateRanges()
            live.addUpdateRange(0, total)
            live.needsUpdate = true
        }
    }
    return { update, bind, range }
}
