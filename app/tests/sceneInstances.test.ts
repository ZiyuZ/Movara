import { expect, test } from 'bun:test'
import {
    BoxGeometry,
    Group,
    InstancedMesh,
    Matrix4,
    MeshBasicMaterial,
    PerspectiveCamera,
} from 'three'
import { staticInstances } from '../src/viewport/sceneInstances'

const places = [
    [0, -8],
    [0, -45],
    [0, -990],
    [-500, -200],
    [500, -100],
    [0, 190],
    [0, 500],
    [0, 800],
]
function scenery() {
    const root = new Group()
    const props = new InstancedMesh(new BoxGeometry(), new MeshBasicMaterial(), places.length)
    props.castShadow = true
    root.position.x = 100
    places.forEach(([x, z], i) =>
        props.setMatrixAt(i, new Matrix4().makeTranslation(x - 100, 0, z)),
    )
    root.add(props)
    return { root, props }
}

function depths(mesh: InstancedMesh) {
    return Array.from({ length: mesh.count }, (_, i) => mesh.instanceMatrix.array[i * 16 + 14])
}

test('static batches follow a moving camera, keep offscreen shadows and retain the rear-view feed', () => {
    const { root, props } = scenery()
    const camera = new PerspectiveCamera(60, 1, 0.1, 2000)
    root.userData.movaraStaticInstances = true
    const compact = staticInstances(root)!
    const distant = root.children[1] as InstancedMesh
    expect(distant.castShadow).toBeFalse()
    expect(distant.geometry).toBe(props.geometry)
    compact(camera, 'high', false)
    expect(depths(props)).toEqual([-8, -45])
    expect(depths(distant)).toEqual([-990])
    const revision = props.instanceMatrix.version
    compact(camera, 'high', false)
    expect(props.instanceMatrix.version).toBe(revision)
    compact(camera, 'high', true)
    expect(props.count + distant.count).toBe(places.length)
    expect(depths(props)).toContain(190)
    camera.rotation.y = Math.PI
    compact(camera, 'high', false)
    expect(depths(props)).toEqual([-8, 190])
    expect(depths(distant)).toEqual([500, 800])
    compact(camera, 'performance', true)
    expect(props.count).toBe(0)
    expect(depths(distant)).toEqual(places.map((p) => p[1]))
    camera.rotation.y = 0
    compact(camera, 'balanced', false)
    expect(depths(props)).toEqual([-8, -45])
    expect(depths(distant)).toEqual([-990])
})
test('unmarked or individually tinted batches are left intact', () => {
    const { root, props } = scenery()
    expect(staticInstances(root)).toBeUndefined()
    root.userData.movaraStaticInstances = true
    props.setColorAt(0, props.material.color)
    expect(staticInstances(root)).toBeUndefined()
    expect(depths(props)).toEqual(places.map((p) => p[1]))
})
