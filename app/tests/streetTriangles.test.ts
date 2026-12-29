import { expect, test } from 'bun:test'
import { BufferGeometry, Matrix4, PerspectiveCamera, Vector3 } from 'three'
import { spatialIndex, streetTriangles } from '../src/viewport/streetTriangles'
import { mirrorCamera, StreetVisibility } from '../src/viewport/streetVisibility'

test('a welded road retains tile coordinates, lane attributes, hard edges and winding', () => {
    const positions = new Float32Array([
        0, 0, 0, 0, 0, 1, 1, 0, 1, 0, 0, 0, 1, 0, 1, 1, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1,
    ])
    const widths = new Float32Array(18)
    const paving = new Float32Array(27)
    const input = { positions, widths, paving, colors: new Float32Array(27) }
    const { geometry } = streetTriangles(input)
    const { position, normal } = geometry.attributes
    expect(position.count).toBe(7)
    expect(normal.getY(0)).toBe(1)
    expect(normal.getX(4)).toBe(1)
    const indices = geometry.index!.array
    for (let i = 0; i < indices.length; i++) {
        expect(position.getX(indices[i])).toBe(positions[i * 3])
        expect(position.getY(indices[i])).toBe(positions[i * 3 + 1])
        expect(position.getZ(indices[i])).toBe(positions[i * 3 + 2])
    }
    widths[7] = -4
    paving[13] = 0.1
    const separate = streetTriangles(input).geometry
    expect(separate.attributes.position.count).toBe(9)
    expect(separate.attributes.lane.getY(3)).toBe(-4)
    expect(separate.attributes.paving.getY(4)).toBeCloseTo(0.1)
    expect(geometry.attributes.lane.getY(3)).toBe(0)
})

test('visibility updates only the draw list and restores mirror and crossing triangles', () => {
    const positions = new Float32Array([
        -1, 0, -50, 1, 0, -51, 0, 0, -49, -1, 0, 50, 1, 0, 51, 0, 0, 49, 350, 0, -2, -2, 0, -35, 2,
        0, -35, 500, 0, 0, 501, 0, 0, 502, 1, 1,
    ])
    const indices = Uint32Array.from({ length: 24_000 }, (_, i) => i % 12)
    const mesh = streetTriangles({ positions, indices, colors: positions.slice() }, 1, 50)
    const camera = new PerspectiveCamera(45, 1, 0.1, 600)
    const eyes = new StreetVisibility()
    const g = mesh.geometry
    const v = g.attributes.position
    const update = mesh.update!
    update(eyes.update(camera))
    expect(g.drawRange.count).toBe(12000)
    expect(g.index!.array[0]).toBe(0)
    expect(g.index!.array[6000]).toBe(6)
    const version = g.index!.version
    camera.position.x = 0.2
    update(eyes.update(camera))
    expect(g.index!.version).toBe(version)
    update(
        eyes.update(camera, {
            point: new Vector3(),
            yaw: Math.PI / 2,
            pitch: 0,
            length: 5,
            width: 2,
            height: 1.5,
        }),
    )
    expect(g.drawRange.count).toBe(18000)
    const union = g.index!.version
    mesh.range!(camera)
    expect(g.drawRange.count).toBe(12000)
    expect(g.drawRange.start).toBe(0)
    mesh.range!(mirrorCamera(1))
    expect(g.drawRange.start).toBeGreaterThan(0)
    expect(g.drawRange.start + g.drawRange.count).toBe(18000)
    expect(g.index!.array[17997]).toBe(3)
    mesh.range!()
    expect(g.drawRange.count).toBe(18000)
    expect(g.index!.version).toBe(union)
    expect(g.attributes.position).toBe(v)
    camera.position.x = 2000
    update(eyes.update(camera))
    expect(g.drawRange.count).toBe(0)
    camera.position.x = 0
    camera.rotation.y = Math.PI
    update(eyes.update(camera))
    expect(g.drawRange.count).toBe(6000)
    expect(g.index!.array[0]).toBe(3)
    expect(indices[0]).toBe(0)
})

test('a transformed Z-up detail tile uses horizontal world cells and retains 16-bit indices', () => {
    const positions = new Float32Array([
        50, 60, 0, 51, 60, 0, 51, 61, 0,
        50, -60, 0, 51, -60, 0, 51, -61, 0,
    ])
    const world = new Matrix4().makeRotationX(-Math.PI / 2).setPosition(-50, 0, 0)
    const g = new BufferGeometry()
    const batch = spatialIndex(g, positions, new Uint16Array([0, 1, 2, 3, 4, 5]), 1, 44, world)
    const camera = new PerspectiveCamera(45, 1, 0.1, 600)
    const views = new StreetVisibility()
    batch.update(views.update(camera))
    expect(g.index!.array).toBeInstanceOf(Uint16Array)
    expect(g.drawRange.count).toBe(3)
    expect(g.index!.array[0]).toBe(0)
    camera.rotation.y = Math.PI
    batch.update(views.update(camera))
    expect(g.drawRange.count).toBe(3)
    expect(g.index!.array[0]).toBe(3)
    g.dispose()
})
