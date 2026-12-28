import { expect, test } from 'bun:test'
import { InstancedMesh, MeshBasicMaterial, PlaneGeometry, PerspectiveCamera } from 'three'
import { treeShadows } from '../src/viewport/treeShadows'
import { treeLevel } from '../src/viewport/treeDistance'
import { sunlight } from '../src/viewport/daylight'

test('tree shadow casters share instance transforms and stay out of primary views', () => {
    const stand = () => new InstancedMesh(new PlaneGeometry(), new MeshBasicMaterial(), 10)
    const trunks = [stand(), stand()]
    const leaves = [stand(), stand()]
    const frame = treeShadows(leaves, trunks)
    const sun = sunlight('high')
    const camera = new PerspectiveCamera()
    leaves[0].count = 4
    frame.update()
    for (const source of [...leaves, ...trunks]) {
        const shadow = source.children[0] as InstancedMesh
        expect(shadow.instanceMatrix).toBe(source.instanceMatrix)
        expect(shadow.material).toBe(source.material)
        expect(shadow.count).toBe(source.count)
        expect(camera.layers.test(shadow.layers)).toBe(false)
        expect(sun.light.shadow.camera.layers.test(shadow.layers)).toBe(true)
        expect(sun.light.shadow.camera.layers.test(source.layers)).toBe(true)
    }
    expect((leaves[0].children[0] as InstancedMesh).geometry).toBe(leaves[1].geometry)
    frame.dispose()
    sun.dispose()
    expect(leaves[0].children.length).toBe(0)
})

test('a tree in the transition band does not flicker between meshes', () => {
    for (const [i, threshold] of [60, 180, 660].entries()) {
        expect(treeLevel(threshold ** 2, i, true)).toBe(i)
        expect(treeLevel(threshold ** 2, i + 1, true)).toBe(i + 1)
    }
})
