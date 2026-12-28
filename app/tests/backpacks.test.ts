import { expect, test } from 'bun:test'
import { Bone, Group, Mesh } from 'three'
import { Backpacks } from '../src/viewport/backpacks'
import { walkerIndex } from '../src/viewport/vehicleIdentity'

test('recurring walks sample different silhouettes without changing an existing passenger', () => {
    const batch = [457, 469, 481, 493, 505]
    const people = batch.map((id) => walkerIndex(id, 4))
    expect(new Set(people).size).toBe(4)
    expect(people).toEqual(batch.reverse().map((id) => walkerIndex(id, 4)).reverse())
})

test('baggage attaches to the upper spine, sharing geometry but not the pose', () => {
    const packs = new Backpacks()
    const bodies = ['left', 'right'].map(() => {
        const body = new Group()
        const spine = new Bone()
        spine.name = 'crl_spine01__C'
        body.add(spine)
        packs.attach(body, 'assets/carla/asiam01_g2.glb', 'TravelPack', 17)
        return body
    })
    const [a, b] = bodies.map((body) => body.getObjectByName('TravelPack') as Mesh)
    expect(a.geometry).toBe(b.geometry)
    expect(a.parent?.name).toBe('crl_spine01__C')
    expect(a.parent).not.toBe(b.parent)
    a.geometry.computeBoundingSphere()
    expect(a.geometry.boundingSphere!.radius).toBeLessThan(0.4)
    let disposed = 0
    a.geometry.addEventListener('dispose', () => disposed++)
    packs.dispose()
    expect(disposed).toBe(1)
})
