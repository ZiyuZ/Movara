import { expect, test } from 'bun:test'
import { MeshoptDecoder } from 'three/addons/libs/meshopt_decoder.module.js'
import { defaults, workshopCars, workshopLivery, workshopModels } from '../src/lib/streetFiles'
import { NearbyCars } from '../src/viewport/nearbyCars'

test('nearby selection respects the driving scope, local budget and hysteresis', () => {
    const cars = new NearbyCars()
    cars.begin('a', 'drive', false, 'high')
    expect(cars.accepts(5)).toBeFalse()
    cars.begin('a', 'drive', true, 'performance')
    for (const id of [5, 3, 2, 1]) cars.consider(id, (id * 8) ** 2)
    expect(cars.finish()).toBeFalse()
    expect(cars.has(1)).toBeTrue()
    expect(cars.has(2)).toBeTrue()
    expect(cars.has(3)).toBeFalse()
    cars.begin('a', 'nearby', false, 'performance')
    cars.consider(1, 8 ** 2)
    cars.consider(2, 16 ** 2)
    cars.consider(3, 15 ** 2)
    expect(cars.finish()).toBeTrue()
    cars.begin('b', 'nearby', false, 'balanced')
    expect(cars.has(1)).toBeFalse()
    for (let i = 0; i < 10; i++) cars.consider(i, i * i)
    cars.finish()
    expect(Array.from({ length: 10 }, (_, i) => i).filter((i) => cars.has(i))).toEqual([
        0, 1, 2, 3, 4,
    ])
    cars.begin('b', 'focus', true, 'ultra')
    expect(cars.has(1)).toBeFalse()
    expect(cars.accepts(0)).toBeFalse()
})

test('preload extends beyond the visible upgrades without occupying a slot', () => {
    const cars = new NearbyCars()
    cars.begin('a', 'drive', true, 'high')
    expect(cars.canPreload(190 ** 2)).toBeTrue()
    expect(cars.canPreload(220 ** 2)).toBeFalse()
    cars.consider(1, 190 ** 2)
    cars.consider(2, 105 ** 2)
    cars.finish()
    expect(cars.has(1)).toBeFalse()
    expect(cars.has(2)).toBeTrue()
    cars.begin('a', 'drive', true, 'high')
    cars.consider(2, 119 ** 2)
    expect(cars.finish()).toBeTrue()
    cars.begin('a', 'drive', false, 'ultra')
    expect(cars.canPreload(10)).toBeFalse()
    cars.begin('a', 'focus', true, 'ultra')
    expect(cars.canPreload(10)).toBeFalse()
    cars.begin('a', 'nearby', true, 'performance')
    expect(cars.canPreload(10)).toBeFalse()
})

const still = { x: 0, y: 0, z: 0 }
const eye = { time: 0, position: still, forward: { ...still, x: 1 } }
const east = (x: number) => ({ ...still, x })

test('closing traffic enters both detail stages sooner than receding traffic', () => {
    const cars = new NearbyCars()
    cars.begin('run', 'drive', true, 'high', { ...eye, velocity: east(16) })
    expect(cars.preloadScore(250 ** 2, east(250), east(-15))).toBeFinite()
    expect(cars.preloadScore(250 ** 2, east(250), east(30))).toBe(Infinity)
    expect(cars.preloadScore(250 ** 2, east(-250), east(60))).toBe(Infinity)
    expect(cars.preloadScore(400 ** 2, east(400), east(-200))).toBe(Infinity)
    cars.consider(1, 132 ** 2, east(132), east(-15))
    cars.consider(2, 132 ** 2, east(132), east(17))
    cars.finish()
    expect(cars.has(1)).toBeTrue()
    expect(cars.has(2)).toBeFalse()
})

test('camera motion respects the world to rendering axes, cuts and fixed dense budgets', () => {
    const cars = new NearbyCars()
    const north = { ...still, z: -1 }
    const ahead = { ...still, z: -175 }
    cars.begin('a', 'nearby', false, 'balanced', { ...eye, forward: north })
    cars.begin('a', 'nearby', false, 'balanced', { time: 0.1, position: north, forward: north })
    expect(cars.preloadScore(174 ** 2, ahead, still)).toBeFinite()
    expect(cars.preloadScore(174 ** 2, ahead, { ...still, y: 10 })).toBe(Infinity)
    cars.begin('a', 'nearby', false, 'balanced', { time: 0.2, position: east(400), forward: north })
    expect(cars.preloadScore(175 ** 2, { ...ahead, x: 400 }, still)).toBe(Infinity)
    for (let i = 0; i < 1500; i++) cars.consider(i, 60 ** 2, { ...north, z: -60 }, still)
    cars.consider(1500, 35 ** 2, { ...north, z: -35 }, still)
    cars.finish()
    expect(cars.has(1500)).toBeTrue()
    expect(Array.from({ length: 1501 }, (_, i) => i).filter(i => cars.has(i))).toHaveLength(5)
})

interface Node {
    name: string
    mesh?: number
    translation: number[]
    extras?: { movaraDoor?: { slot: string } }
}
async function read(file: string) {
    const data = await Bun.file(new URL('../public/' + file, import.meta.url)).arrayBuffer()
    const header = new DataView(data)
    const length = header.getUint32(12, true)
    const model = JSON.parse(new TextDecoder().decode(new Uint8Array(data, 20, length)))
    const nodes: Node[] = model.nodes
    const rig = nodes.filter((n) => n.mesh == null).map((n) => [n.name, n.translation, n.extras])
    return { data, model, nodes, rig, start: 28 + length }
}

test('close-up variants decode with the deployed loader and keep the complete rig', async () => {
    await MeshoptDecoder.ready
    expect(workshopCars.size).toBe(workshopModels.length)
    for (const [base, variant] of workshopCars) {
        expect(defaults.vehicles).not.toContain(variant)
        const normal = await read(base)
        const { model, data, rig, nodes, start } = await read(variant)
        const vehicle = model.scenes[0].extras.movaraVehicle
        expect(vehicle).toEqual(normal.model.scenes[0].extras.movaraVehicle)
        expect(base).toBe('assets/vehicles/' + vehicle.model + '.glb')
        const key = vehicle.model as keyof typeof workshopLivery
        for (const asset of [normal.model, model])
            expect(asset.materials.some((m: { name: string }) => m.name === 'paint')).toBe(
                workshopLivery[key] === null,
            )
        expect(rig).toEqual(normal.rig)
        const slots = nodes.flatMap((n) => n.extras?.movaraDoor?.slot ?? []).sort()
        expect(slots).toEqual(
            vehicle.model === 'HigerA10'
                ? ['FrontRight', 'FrontRight', 'RearRight', 'RearRight']
                : ['FrontLeft', 'FrontRight', 'RearLeft', 'RearRight'],
        )
        for (const side of ['Left', 'Right']) {
            const axle = (end: string) =>
                nodes.find((n) => n.name === 'Wheel_' + end + '_' + side)!.translation[0]
            expect(axle('Front') - axle('Rear')).toBeCloseTo(vehicle.wheelbase, 4)
        }
        expect(data.byteLength).toBeLessThan(1_200_000)
        for (const channel of [
            'Brake',
            'LeftSignal',
            'RightSignal',
            'LowBeam',
            'Reverse',
            'Stop',
            'Tail',
        ]) {
            expect(nodes.filter((n) => n.name === channel)).toHaveLength(1)
        }
        for (const mesh of model.meshes) {
            for (const p of mesh.primitives) {
                const { count } = model.accessors[p.attributes.POSITION]
                const accessor = model.accessors[p.indices]
                const view = model.bufferViews[accessor.bufferView]
                const ext = view.extensions.EXT_meshopt_compression
                const out = new Uint8Array(view.byteLength)
                MeshoptDecoder.decodeGltfBuffer(
                    out,
                    ext.count,
                    ext.byteStride,
                    new Uint8Array(data, start + ext.byteOffset, ext.byteLength),
                    ext.mode,
                )
                const indices =
                    ext.byteStride === 2 ? new Uint16Array(out.buffer) : new Uint32Array(out.buffer)
                expect(indices.length).toBe(accessor.count)
                expect(indices.every((i) => i < count)).toBeTrue()
                for (const attr of Object.values(p.attributes) as number[]) {
                    const a = model.accessors[attr]
                    const v = model.bufferViews[a.bufferView]
                    const e = v.extensions.EXT_meshopt_compression
                    const values = new Uint8Array(v.byteLength)
                    MeshoptDecoder.decodeGltfBuffer(
                        values,
                        e.count,
                        e.byteStride,
                        new Uint8Array(data, start + e.byteOffset, e.byteLength),
                        e.mode,
                    )
                    expect(e.count).toBe(count)
                    if (a.componentType === 5126)
                        expect(new Float32Array(values.buffer).every(Number.isFinite)).toBeTrue()
                }
            }
        }
    }
})
