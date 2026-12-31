import ClipperLib from 'clipper-lib'
import { Float32BufferAttribute, PlaneGeometry, ShapeUtils, Vector2, type Vector3 } from 'three'

type Point = [number, number]

export type SceneGround = {
    level: number
    cuts: [number, number, number, number][]
    /** Simple footprints in project XY, for curved or oblique openings. */
    openings?: Point[][]
    tint?: string
    markPiers?: boolean
    /** These road IDs have their deck, abutments and supports in the scene GLB. */
    customBridges?: string[]
    /** All walkable surfaces, including indoor paths, are modelled in the scene. */
    customSidewalks?: boolean
}

function validOpenings(input: unknown): input is Point[][] {
    let vertices = 0
    return Array.isArray(input) && input.length <= 64 && input.every((ring) =>
        Array.isArray(ring) && ring.length >= 3 && (vertices += ring.length) <= 4096 &&
        ring.every((p) => Array.isArray(p) && p.length === 2 && p.every(Number.isFinite)),
    )
}

/** Allow project scenery to contain a below-grade road or car park. */
export function sceneGround(input: unknown): SceneGround | undefined {
    const g = input as SceneGround | undefined
    if (!g || !Number.isFinite(g.level) || !Array.isArray(g.cuts) || g.cuts.length > 64) return
    if (
        g.cuts.every(
            (cut) =>
                Array.isArray(cut) &&
                cut.length === 4 &&
                cut.every(Number.isFinite) &&
                cut[0] < cut[2] &&
                cut[1] < cut[3],
        )
    )
        return {
            level: g.level,
            cuts: g.cuts,
            openings: validOpenings(g.openings) ? g.openings : undefined,
            markPiers: g.markPiers === true,
            customSidewalks: g.customSidewalks === true,
            customBridges:
                Array.isArray(g.customBridges) &&
                g.customBridges.every((road) => typeof road === 'string' && road.length)
                    ? g.customBridges
                    : undefined,
            tint: typeof g.tint === 'string' && /^#[\da-f]{6}$/i.test(g.tint) ? g.tint : undefined,
        }
}

const { Clipper, PolyType, ClipType, PolyFillType, PolyTree } = ClipperLib
const mm = 1000
const side = 12000
const divisions = 64

// Clip just the affected cells of the regular grid. A single giant polygon
// causes depth artefacts at grazing angles. Union overlapping excavations
// and keep islands, including a hole completely inside a single cell.
export function groundPlane(center: Vector3, ground?: SceneGround) {
    const plane = new PlaneGeometry(side, side, divisions, divisions)
    if (!ground?.cuts.length && !ground?.openings?.length) return plane
    const cells = new Map<number, ClipperLib.Paths>()
    const cell = (x: number) => Math.floor((x / (side * mm) + 0.5) * divisions)
    const add = (ring: Point[]) => {
        const path = ring.map(([x, y]) => ({
            X: Math.round((x - center.x) * mm),
            Y: Math.round((y + center.z) * mm),
        }))
        if (!path.every(({ X, Y }) => Math.abs(X) <= 1e9 && Math.abs(Y) <= 1e9)) return
        if (!Clipper.Orientation(path)) path.reverse()
        const cx = path.map(({ X }) => cell(X))
        const cy = path.map(({ Y }) => cell(-Y))
        const lastX = Math.min(divisions - 1, Math.max(...cx))
        const lastY = Math.min(divisions - 1, Math.max(...cy))
        const firstX = Math.max(0, Math.min(...cx))
        for (let j = Math.max(0, Math.min(...cy)); j <= lastY; j++) {
            for (let i = firstX; i <= lastX; i++) {
                const k = j * divisions + i
                const paths = cells.get(k) ?? []
                paths.push(path)
                cells.set(k, paths)
            }
        }
    }
    for (const [a, b, c, d] of ground.cuts) add([[a, b], [c, b], [c, d], [a, d]])
    for (const ring of ground.openings ?? []) add(ring)
    if (!cells.size) return plane

    const positions = Array.from(plane.attributes.position.array)
    const uv = Array.from(plane.attributes.uv.array)
    const normals = Array.from(plane.attributes.normal.array)
    const indices: number[] = []
    const index = plane.getIndex()!
    const contour = (node: ClipperLib.PolyNode) =>
        node.Contour().map(({ X, Y }) => new Vector2(X / mm, Y / mm))
    for (let k = 0; k < divisions * divisions; k++) {
        const cuts = cells.get(k)
        if (!cuts) {
            for (let n = 0; n < 6; n++) indices.push(index.getX(k * 6 + n))
            continue
        }
        const clip = new Clipper()
        clip.StrictlySimple = true
        const corner = k + Math.floor(k / divisions)
        const rect = [corner, corner + divisions + 1, corner + divisions + 2, corner + 1]
        clip.AddPath(rect.map((n) => ({
            X: positions[n * 3] * mm, Y: positions[n * 3 + 1] * mm,
        })), PolyType.ptSubject, true)
        clip.AddPaths(cuts, PolyType.ptClip, true)
        const tree = new PolyTree()
        clip.Execute(ClipType.ctDifference, tree, PolyFillType.pftNonZero, PolyFillType.pftNonZero)
        for (let node = tree.GetFirst(); node; node = node.GetNext()) {
            if (node.IsHole()) continue
            const outer = contour(node)
            const holes = node.Childs().map(contour)
            const start = positions.length / 3
            const triangles = ShapeUtils.triangulateShape(outer, holes)
            for (const ring of [outer, ...holes]) {
                for (const { x, y } of ring) {
                    positions.push(x, y, 0)
                    uv.push(0.5 + x / side, 0.5 + y / side)
                    normals.push(0, 0, 1)
                }
            }
            for (const [a, b, c] of triangles) indices.push(start + a, start + b, start + c)
        }
    }
    plane.setAttribute('position', new Float32BufferAttribute(positions, 3))
    plane.setAttribute('uv', new Float32BufferAttribute(uv, 2))
    plane.setAttribute('normal', new Float32BufferAttribute(normals, 3))
    plane.setIndex(indices)
    return plane
}
