import { test, expect } from 'bun:test'
import { BoxGeometry, Group, Mesh, MeshBasicMaterial, PerspectiveCamera } from 'three'
import type { DoorState } from '../src/generated'
import { vehicleShadow } from '../src/viewport/vehicleShadow'

test('only actuated parts leave the shared rigid shadow, including paired plug doors', () => {
    const car = new Group()
    const paint = new MeshBasicMaterial()
    const box = new BoxGeometry()
    for (const name of ['Chassis', 'Leaf1', 'Leaf2', 'Wheel_Front_Right', 'Wheel_Rear_Right']) {
        const pivot = new Group()
        pivot.name = name
        if (name.startsWith('Leaf')) pivot.userData.movaraDoor = { slot: 'RearRight', kind: 'plug' }
        const part = new Mesh(box, paint)
        part.castShadow = true
        pivot.add(part)
        car.add(pivot)
    }
    const shadow = vehicleShadow(car)!
    const a = car.clone()
    const b = car.clone()
    const move = shadow.bind(a)
    const other = shadow.bind(b)
    const ca = a.children.at(-1) as Mesh
    const cb = b.children.at(-1) as Mesh
    const state = () => a.children.slice(0, 5).map((g) => g.children[0].castShadow)
    const closed = ca.geometry
    const open: DoorState = { fraction: [0, 0, 0, 1], requested: [false, false, false, true] }
    move(open, 0.22, 90 ** 2)
    expect(state()).toEqual([false, true, true, false, false])
    expect(ca.visible).toBe(true)
    expect(ca.geometry.drawRange.count).toBe(3 * 36)
    expect(ca.geometry.attributes.position).toBe(closed.attributes.position)
    expect(cb.geometry).toBe(closed)
    other(open, 0, 1)
    expect(cb.geometry).toBe(ca.geometry)
    move(open, 0.22, 8 ** 2)
    expect(state()).toEqual([false, true, true, true, false])
    expect(ca.geometry.drawRange.count).toBe(2 * 36)
    expect(cb.geometry.drawRange.count).toBe(3 * 36)
    move(undefined, 0, 1)
    expect(state().some(Boolean)).toBe(false)
    expect(ca.geometry).toBe(closed)
    shadow.dispose()
    box.dispose()
    paint.dispose()
})

test('a reduction preserves the open-door index selection in already bound shadows', () => {
    const car = new Group()
    const box = new BoxGeometry(1, 1, 1, 24, 24, 24)
    const paint = new MeshBasicMaterial()
    const fixed = new Mesh(box, paint)
    fixed.castShadow = true
    const door = fixed.clone()
    door.userData.movaraDoor = { slot: 'RearRight' }
    car.add(fixed, door)
    const shadow = vehicleShadow(car)!
    const a = car.clone()
    const move = shadow.bind(a)
    const shell = a.children.at(-1) as Mesh
    move({ fraction: [0, 0, 0, 1], requested: [false, false, false, true] }, 0, 1)
    expect(shell.geometry.drawRange.count).toBe(box.index!.count)
    shadow.simplify({
        request({ index }, receive) {
            receive([Uint32Array.from([...index.slice(-3), ...index.slice(0, 3)])])
        },
    })
    expect(shell.geometry.drawRange.count).toBe(3)
    expect(Array.from(shell.geometry.index!.array.slice(0, 3)))
        .toEqual(Array.from(box.index!.array.slice(0, 3)))
    move(undefined, 0, 1)
    expect(shell.geometry.drawRange.count).toBe(6)
    shadow.dispose()
    box.dispose()
    paint.dispose()
})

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
