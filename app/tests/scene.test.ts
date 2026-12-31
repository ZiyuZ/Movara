import { expect, test } from 'bun:test'
import { AnimationClip, Group, Matrix4, Mesh, NumberKeyframeTrack, Object3D, Raycaster, Vector3 } from 'three'
import { sceneAnchors, sceneRoofs } from '../src/viewport/sceneAnchors'
import { sceneTimeline } from '../src/viewport/sceneTimeline'
import { sceneTiles, tilePool } from '../src/viewport/sceneTiles'
import { sceneGround, groundPlane } from '../src/viewport/sceneGround'
import { treeLevel } from '../src/viewport/treeDistance'

const flush = () => new Promise((resolve) => setTimeout(resolve, 0))

test('combined meshes preserve the individual roof footprints and heading under recentering', () => {
    const m = new Matrix4().makeScale(2, 2, 2).setPosition(10, 4, 15)
    const roofs = sceneRoofs([[2, 5, 2, -3, 4, 8], [1, 0, 1, 0, 0, 2], [NaN]], m)
    expect(roofs).toEqual([{ x: 14, z: 17, w: 16, d: 8, height: 16, a: Math.PI / 2 }])
    expect(sceneRoofs(undefined, m)).toEqual([])
})

test('large maps keep foliage detail stable while driving near a level boundary', () => {
    let level = 0
    const trip = [60, 66, 60, 180, 195, 180, 620, 701, 620.1, 619, 161, 54]
    expect(trip.map((m) => (level = treeLevel(m * m, level, true)))).toEqual([
        0, 1, 1, 1, 2, 2, 2, 3, 3, 2, 1, 0,
    ])
    expect(treeLevel(10 ** 2, 3, true)).toBe(0)
    expect(treeLevel(900 ** 2, 0, false)).toBe(1)
    expect(treeLevel(90 ** 2, 0, false)).toBe(0)
    expect(treeLevel(90 ** 2, 1, false)).toBe(1)
})

test('striped bridge piers require an explicit opt-in from the scene', () => {
    const ground = { level: -0.1, cuts: [] }
    expect(sceneGround(ground)?.markPiers).toBe(false)
    expect(sceneGround({ ...ground, customSidewalks: true })?.customSidewalks).toBe(true)
    expect(sceneGround({ ...ground, customSidewalks: 'true' })?.customSidewalks).toBe(false)
    expect(sceneGround({ ...ground, markPiers: true })?.markPiers).toBe(true)
    const decks = ['road_A', '7@1']
    expect(sceneGround({ ...ground, customBridges: decks })?.customBridges).toEqual(decks)
    expect(sceneGround({ ...ground, customBridges: [42] })?.customBridges).toBeUndefined()
})

test('dense tree and light layers follow the scene root and skip invalid points independently', () => {
    const rows: unknown[] = []
    sceneAnchors(
        {
            trees: [
                [-35, 0, -187, 3, 9, 1.5, 0, '#ddcbaa'],
                [1, 2, 3, 0, 0, 1, 1, '#111111'],
            ],
            lamps: [
                [0, 4, NaN, 2, 0, 1],
                [8, 13, -65, 23, -3, 1.5],
            ],
        },
        new Matrix4().makeTranslation(35, -4, 187),
        (a, p) => {
            rows.push([a.movara, ...p.toArray(), a.radius, a.yaw])
        },
    )
    expect(rows).toEqual([
        ['tree', 0, -4, 0, 3, 1.5],
        ['lamp', 43, 9, 122, 23, -3],
    ])
})

test('scene animation stays on the simulation clock across pauses, wraps and seeks', () => {
    const root = new Group()
    const train = new Object3D()
    train.name = 'train'
    root.add(train)
    const clip = new AnimationClip('rail', 10, [
        new NumberKeyframeTrack('train.position[x]', [0, 10], [0, 100]),
    ])
    expect(sceneTimeline(root, [clip])).toBeUndefined()
    root.userData.movaraTimeline = ['rail']
    const live = sceneTimeline(root, [clip])!
    for (const [time, x] of [
        [5, 50],
        [5, 50],
        [12, 20],
        [9, 90],
        [NaN, 90],
        [-1, 0],
        [10, 0],
    ]) {
        live.seek(time)
        expect(train.position.x).toBeCloseTo(x)
    }
    live.dispose()
})

test('scene details are local files with unique names and finite ordered bounds', () => {
    const bounds = [-10, -20, 30, 40]
    const entries = [
        { file: '2_3.glb', bounds },
        { file: '../outside.glb', bounds },
        { file: 'bad.glb', bounds: [1, 2, -1, 2] },
        { file: '2_3.glb', bounds },
        { file: 'nan.glb', bounds: [0, 0, 1, NaN] },
        null,
    ]
    expect(sceneTiles('assets/City.glb', entries)).toHaveLength(0)
    expect(sceneTiles('scenes/City.glb', entries)).toEqual([
        { path: 'scenes/City/2_3.glb', bounds },
    ])
})

test('camera jumps bound reads and release late tiles exactly once', async () => {
    const entries = Array.from({ length: 30 }, (_, i) => ({
        file: i + '.glb',
        bounds: [i * 20, 0, i * 20 + 5, 10],
    }))
    const tiles = sceneTiles('scenes/Park.glb', entries)
    const requests: { path: string; signal: AbortSignal; finish: () => void }[] = []
    const shown: string[] = [],
        released: string[] = []
    const pool = tilePool<string>(
        tiles,
        (path, signal) =>
            new Promise((resolve) => requests.push({ path, signal, finish: () => resolve(path) })),
        (m) => shown.push(m),
        (m) => released.push(m),
        () => {
            throw new Error('unexpected warning')
        },
    )
    pool.update(0, 0, 0, 1000)
    expect(requests.map((r) => r.path)).toEqual(tiles.slice(0, 2).map((t) => t.path))
    requests[0].finish()
    await flush()
    expect(requests.length).toBe(3)
    pool.update(0, 0, 0, 0)
    expect(requests[1].signal.aborted).toBe(true)
    requests[1].finish()
    pool.dispose()
    requests[2].finish()
    await flush()
    pool.update(0, 0, 0, 1000)
    pool.dispose()
    expect(shown).toEqual([tiles[0].path])
    expect(released.sort()).toEqual(
        tiles
            .slice(0, 3)
            .map((t) => t.path)
            .sort(),
    )
    expect(requests.length).toBe(3)
})

test('switching panels keeps decoded scenery and suspends work for the hidden camera', async () => {
    const tiles = sceneTiles('scenes/Station.glb', [0, 1, 2].map((i) => ({
        file: i + '.glb', bounds: [i * 3, 0, i * 3 + 2, 3],
    })))
    const reads: string[] = [], released: string[] = []
    const pool = tilePool(tiles, async (path) => {
        reads.push(path)
        return path
    }, () => {}, (path) => released.push(path), () => {})
    pool.update(0, 0, 0, 30)
    pool.suspend()
    await flush()
    expect(reads.length).toBe(2)
    pool.update(0, 0, 0, 30)
    await flush()
    pool.suspend()
    pool.update(0, 0, 0, 30)
    await flush()
    expect(reads).toEqual(tiles.map((t) => t.path))
    expect(released).toEqual([])
    pool.dispose()
    expect(released).toEqual(reads)
})

test('recent views detach off-screen, restore without decoding and evict by decoded size', async () => {
    const tiles = sceneTiles('scenes/Town.glb', [0, 1, 2, 3].map((i) => ({
        file: i + '.glb', bounds: [i * 500, 0, i * 500 + 2, 2],
    })))
    const visible = new Set<string>()
    const reads: string[] = [], released: string[] = []
    const pool = tilePool(tiles, async (path) => {
        reads.push(path)
        return path
    }, (path) => visible.add(path), (path) => {
        visible.delete(path)
        released.push(path)
    }, () => {}, undefined, {
        maxBytes: 12,
        hide(path) {
            visible.delete(path)
            return path === tiles[3].path ? 16 : 6
        },
    })
    for (const i of [0, 1, 2, 0, 2, 3]) {
        pool.update(i * 500, 0, 0, 50)
        await flush()
        expect([...visible]).toEqual([tiles[i].path])
    }
    expect(reads).toEqual(tiles.map((tile) => tile.path))
    expect(released).toEqual([tiles[1].path])
    pool.update(0, 0, 900, 50)
    expect(visible.size).toBe(0)
    expect(released).toEqual([tiles[1].path, tiles[3].path])
    pool.update(0, 0, 0, 50)
    expect([...visible]).toEqual([tiles[0].path])
    pool.dispose()
    pool.dispose()
    expect(released.sort()).toEqual([...reads].sort())
})

test('streaming follows the lenses, retaining decoded side streets when turning around', async () => {
    const tiles = sceneTiles('scenes/Station.glb', [-160, -10, 150].map((x, i) => ({
        file: i + '.glb', bounds: [x, 0, x + 20, 10],
    })))
    const reads: string[] = [], released: string[] = []
    const pool = tilePool(tiles, async (path) => {
        reads.push(path)
        return path
    }, () => {}, (path) => released.push(path), () => {})
    pool.update(0, 0, 0, 200, (tile) => tile === tiles[2])
    await flush()
    expect(reads).toEqual([tiles[1].path, tiles[2].path])
    pool.update(0, 0, 0, 200, (tile) => tile === tiles[0])
    await flush()
    pool.update(0, 0, 0, 200, (tile) => tile === tiles[2])
    await flush()
    expect(reads).toEqual([tiles[1].path, tiles[2].path, tiles[0].path])
    expect(released).toEqual([])
    pool.dispose()
    expect(released).toHaveLength(3)
})

test('the visible set is capped and retains a hysteresis band at tile seams', async () => {
    const entries = Array.from({ length: 25 }, (_, i) => ({
        file: i + '.glb',
        bounds: [i * 50, 0, i * 50 + 5, 10],
    }))
    const tiles = sceneTiles('scenes/Park.glb', entries)
    const shown = new Set<string>()
    const pool = tilePool(
        tiles,
        async (path) => path,
        (m) => shown.add(m),
        (m) => shown.delete(m),
        () => {},
    )
    pool.update(0, 0, 0, 2000)
    await flush()
    expect(shown.size).toBe(16)
    pool.update(0, 0, 150, 100)
    expect(shown.has(tiles[0].path)).toBe(true)
    pool.update(0, 0, 260, 100)
    expect(shown.size).toBe(0)
    pool.dispose()
})

test('oblique trenches cross cells and overlap a rectangular entrance without removing the verge', () => {
    const deck = { level: 0, cuts: [[101, 191, 118, 217]] }
    expect(sceneGround({ ...deck, openings: [[[1, 2], [3, 4], [5, NaN]]] })?.openings).toBeUndefined()
    const ground = sceneGround({
        ...deck,
        openings: [
            [[48, 126], [52, 122], [321, 391], [317, 395]],
            [[140, 240], [140, 260], [158, 260], [158, 240]],
        ],
    })
    const plane = groundPlane(new Vector3(100, 0, -200), ground)
    const mesh = new Mesh(plane)
    const solid = (x: number, y: number) =>
        new Raycaster(new Vector3(x - 100, y - 200, 10), new Vector3(0, 0, -1))
            .intersectObject(mesh).length > 0
    for (const x of [59, 101, 147, 229, 287, 293]) {
        expect(solid(x, x + 74)).toBe(false)
        expect(solid(x, x + 66)).toBe(true)
    }
    expect(solid(149, 246)).toBe(false)
    expect(solid(115, 212)).toBe(false)
    expect(solid(124, 218)).toBe(true)
    expect(plane.attributes.position.count).toBe(plane.attributes.uv.count)
    expect(plane.attributes.position.count).toBe(plane.attributes.normal.count)
    plane.dispose()
    mesh.material.dispose()
})

test('underground entrances cut holes in projected map coordinates', () => {
    expect(sceneGround({ level: 0, cuts: [[1, 2, 3, 1]] })).toBeUndefined()
    expect(sceneGround({ level: 0, cuts: [], tint: '#6b874e' })?.tint).toBe('#6b874e')
    expect(sceneGround({ level: 0, cuts: [], tint: [0, 3] })?.tint).toBeUndefined()
    const ground = sceneGround({ level: -0.06, cuts: [[103, 212, 125, 245]] })
    const mesh = groundPlane(new Vector3(100, 0, -200), ground)
    const p = mesh.attributes.position,
        indices = mesh.getIndex()!
    let area = 0
    for (let i = 0; i < indices.count; i += 3) {
        const a = indices.getX(i),
            b = indices.getX(i + 1),
            c = indices.getX(i + 2)
        area +=
            ((p.getX(b) - p.getX(a)) * (p.getY(c) - p.getY(a)) -
                (p.getX(c) - p.getX(a)) * (p.getY(b) - p.getY(a))) /
            2
    }
    expect(area).toBeCloseTo(12000 ** 2 - 22 * 33)
    mesh.dispose()
})
