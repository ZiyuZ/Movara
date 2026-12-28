import { test, expect } from 'bun:test'
import { BoxGeometry, Group, Mesh, MeshBasicMaterial, PerspectiveCamera } from 'three'
import { vehicleShadow } from '../src/viewport/vehicleShadow'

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
