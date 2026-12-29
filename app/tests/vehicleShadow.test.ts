import { test, expect } from 'bun:test'
import { BoxGeometry, Group, Mesh, MeshBasicMaterial, PerspectiveCamera } from 'three'
import { vehicleShadow } from '../src/viewport/vehicleShadow'

test('a late reduction changes only the shared caster, respecting disposal and door poses', () => {
    const car = new Group()
    const surface = new BoxGeometry(2, 1, 4, 28, 28, 28)
    for (const side of [-1, 1]) {
        const mesh = new Mesh(surface, new MeshBasicMaterial())
        mesh.position.x = side
        mesh.castShadow = true
        car.add(mesh)
    }
    const shadow = vehicleShadow(car)!
    const first = car.clone()
    const move = shadow.bind(first)
    const cast = first.children.at(-1) as Mesh
    const original = surface.index!.array.slice()
    let publish: (indices: Uint32Array[]) => void = () => { throw Error('no reduction') }
    shadow.simplify({
        request(source, done) {
            publish = done
            source.positions.fill(0)
            source.index.fill(0)
        },
    })
    move({ fraction: [0, 0, 0.7, 0], requested: [false, false, true, false] }, 0, 100)
    publish([new Uint32Array([0, 2, 1])])
    expect(cast.visible).toBe(false)
    expect(cast.geometry.drawRange.count).toBe(3)
    expect(surface.index!.array).toEqual(original)
    expect(cast.geometry.attributes.position.array.some((p) => p !== 0)).toBe(true)
    move(undefined, 0, 12)
    expect(cast.visible).toBe(true)
    const next = car.clone()
    shadow.bind(next)
    expect((next.children.at(-1) as Mesh).geometry).toBe(cast.geometry)
    shadow.dispose()
    publish([new Uint32Array([0, 1, 2, 2, 3, 4])])
    expect(cast.geometry.drawRange.count).toBe(3)
    surface.dispose()
})

test('a single shadow follows closed cars, moving doors switch back to the original meshes', () => {
    const car = new Group()
    car.position.x = 31
    for (let x = 0; x < 2; x++) {
        const part = new Mesh(new BoxGeometry(), new MeshBasicMaterial())
        part.position.x = x
        part.castShadow = true
        car.add(part)
    }
    const shadow = vehicleShadow(car)!
    const a = car.clone()
    const b = car.clone()
    const move = shadow.bind(a)
    shadow.bind(b)
    const cast = a.children.at(-1) as Mesh
    expect(cast.geometry).toBe((b.children.at(-1) as Mesh).geometry)
    cast.geometry.computeBoundingBox()
    expect(cast.geometry.boundingBox?.max.x).toBeCloseTo(1.5)
    expect(cast.geometry.index?.count).toBe(72)
    expect(cast.layers.test(new PerspectiveCamera().layers)).toBe(false)
    expect(a.children[0].castShadow).toBe(false)
    move({ fraction: [0, 0, 0, 0.1], requested: [false, false, false, false] }, 0, 100)
    expect(a.children[1].castShadow).toBe(true)
    expect(cast.visible).toBe(false)
    expect(b.children[0].castShadow).toBe(false)
    expect(b.children.at(-1)?.visible).toBe(true)
    move(undefined, 0.25, 25)
    expect(cast.visible).toBe(false)
    move(undefined, 0, 25)
    expect(cast.visible).toBe(true)
    expect(a.children[1].castShadow).toBe(false)
    shadow.dispose()
})
