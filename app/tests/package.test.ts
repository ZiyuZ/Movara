import { expect, test } from 'bun:test'
import { packagePath, packagePreview } from '../src/api/package'
import { detailPath, projectVehicles } from '../src/lib/streetFiles'
import { backgroundTask, tileProgress, useBackground } from '../src/store/background'
import { phasePercent, preparingView, reportPreparation, usePreparation } from '../src/store/loading'
import { sceneTiles, tilePool } from '../src/viewport/sceneTiles'

function prefix(version = 1, flags = 0, vehicle_details?: number) {
    const bytes = new TextEncoder().encode(
        JSON.stringify({
            format: 'movara-project',
            version,
            name: '轨道交通中心',
            roads: 94,
            plans: 19,
            active: 0,
            tiles: 95,
            images: 40,
            vehicles: 10,
            vehicle_details,
            scene: true,
            aerial: true,
            opendrive: true,
        }),
    )
    const header = new DataView(new ArrayBuffer(30))
    header.setUint32(0, 0x04034b50, true)
    header.setUint16(6, flags, true)
    for (const i of [18, 22]) header.setUint32(i, bytes.length, true)
    header.setUint16(26, 13, true)
    return new File([header.buffer, 'manifest.json', bytes], 'TransitHub.movara.zip')
}

test('close-up assets stay with their own project and never mask ordinary cars', async () => {
    expect((await packagePreview(prefix(2, 0, 10))).vehicle_details).toBe(10)
    for (const bad of [prefix(1, 0, 1), prefix(2, 0, 11), prefix(3, 0, 1)]) {
        await expect(packagePreview(bad)).rejects.toThrow()
    }
    const base = 'assets/vehicles/D1.glb'
    const high = 'assets/vehicles/detail/D1.glb'
    const dir = 'packages/a/dynamic/vehicles/'
    const mounted = projectVehicles('a', [
        dir + 'detail/D1.glb', dir + 'D1.glb', dir + 'HigerA10.glb',
        'packages/b/dynamic/vehicles/detail/HigerA10.glb', dir + 'detail/../Gl8.glb',
    ])
    expect(mounted.size).toBe(3)
    expect(mounted.get(base)).toBe(dir + 'D1.glb')
    expect(detailPath(base, mounted)).toBe(high)
    expect(mounted.get(high)).toBe(dir + 'detail/D1.glb')
    expect(detailPath('assets/vehicles/HigerA10.glb', mounted)).toBeUndefined()
    expect(detailPath('assets/vehicles/Gl8.glb', mounted)).toBe('assets/vehicles/detail/Gl8.glb')
})

test('package picker reads only the bounded metadata prefix and sends targets only for traffic', async () => {
    const file = prefix()
    expect((await packagePreview(file)).name).toBe('轨道交通中心')
    for (const bad of [prefix(2), prefix(1, 1), file.slice(0, 64), new Blob(['not a package'])]) {
        await expect(packagePreview(bad)).rejects.toThrow('Invalid Movara package')
    }
    const target = { project_id: 'base', revision: 7 }
    expect(packagePath({ file, part: 'traffic', target })).toBe(
        'projects/import/package?part=traffic&target=base&revision=7',
    )
    expect(packagePath({ file, part: 'static', target })).toBe(
        'projects/import/package?part=static',
    )
    expect(packagePath({ file, part: 'all' })).toBe('projects/import/package?part=all')
})

test('a measured renderer phase never leaves a percentage on an unmeasured phase', () => {
    const before = usePreparation.getState()
    try {
        expect(phasePercent()).toBeUndefined()
        expect(phasePercent(NaN)).toBeUndefined()
        expect(phasePercent(2)).toBe(100)
        reportPreparation('Processing materials', 0.375)
        expect(usePreparation.getState().progress).toBe(37)
        reportPreparation('Compiling 3D scene')
        expect(usePreparation.getState().progress).toBeUndefined()
        reportPreparation('Compiling 3D scene', 0)
        expect(usePreparation.getState().progress).toBe(0)
        reportPreparation('Rendering first frame')
        expect(usePreparation.getState().progress).toBeUndefined()
    } finally {
        usePreparation.setState(before, true)
    }
})

test('background exports and camera streams have separate lifetimes and never gate the viewport', () => {
    const report = tileProgress('Loading satellite tiles')
    const task = backgroundTask()
    report(1, 5)
    expect(useBackground.getState().current?.total).toBe(5)
    task.report('Packaging project', 0, 0)
    report(3, 5)
    expect(useBackground.getState().current?.phase).toBe('Packaging project')
    expect(preparingView(usePreparation.getState())).toBe(false)
    task.finish()
    expect(useBackground.getState().current?.loaded).toBe(3)
    report(2, 2)
    expect(useBackground.getState().current).toBeUndefined()
})

test('mounted scene tile requests stay in their project and release progress on cancellation', async () => {
    const prefix = 'packages/a125e4da-9bae-435a-adb5-385b9b38e47c/static/scene'
    const tiles = sceneTiles(prefix + '.glb', [
        { file: 'tile_1.glb', bounds: [0, 0, 1, 1] },
        { file: '../x.glb', bounds: [0, 0, 1, 1] },
    ])
    expect(tiles.map((t) => t.path)).toEqual([prefix + '/tile_1.glb'])
    const pool = tilePool(
        tiles,
        async (_path, signal) =>
            new Promise<void>((_, reject) =>
                signal.addEventListener('abort', () => reject(Error())),
            ),
        () => {},
        () => {},
        () => {},
        tileProgress('Loading scene tiles'),
    )
    pool.update(0, 0, 2, 100)
    expect(useBackground.getState().current?.total).toBe(1)
    pool.dispose()
    await Bun.sleep(2)
    expect(useBackground.getState().current).toBeUndefined()
})
