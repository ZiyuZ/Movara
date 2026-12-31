import { expect, test } from 'bun:test'
import {
    BoxGeometry,
    Group,
    InstancedMesh,
    Matrix4,
    Mesh,
    MeshBasicMaterial,
    MeshStandardMaterial,
    PerspectiveCamera,
    Vector3,
} from 'three'
import { staticInstances } from '../src/viewport/sceneInstances'
import { parkedSpec, ParkedVehicles } from '../src/viewport/parkedVehicles'
import { StreetVisibility } from '../src/viewport/streetVisibility'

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
    const eyes = new StreetVisibility()
    const mirrors = {
        point: new Vector3(),
        yaw: Math.PI / 2,
        pitch: 0,
        length: 4.5,
        width: 1.85,
        height: 1.5,
    }
    compact(eyes.update(camera), 'high')
    expect(depths(props)).toEqual([-8, -45])
    expect(depths(distant)).toEqual([-990])
    const revision = props.instanceMatrix.version
    compact(eyes.update(camera), 'high')
    expect(props.instanceMatrix.version).toBe(revision)
    compact(eyes.update(camera, mirrors), 'high')
    expect(props.count + distant.count).toBe(places.length - 3)
    expect(depths(distant)).toEqual([-990, 500])
    expect(depths(props)).toContain(190)
    camera.rotation.y = Math.PI
    compact(eyes.update(camera), 'high')
    expect(depths(props)).toEqual([-8, 190])
    expect(depths(distant)).toEqual([500, 800])
    compact(eyes.update(camera, { ...mirrors, yaw: -Math.PI / 2 }), 'performance')
    expect(props.count).toBe(0)
    expect(depths(distant)).toEqual([-8, -45, 190, 500, 800])
    camera.rotation.y = 0
    compact(eyes.update(camera), 'balanced')
    expect(depths(props)).toEqual([-8, -45])
    expect(depths(distant)).toEqual([-990])
})

test('wing mirrors keep their own field of view independent of the forward eye', () => {
    const camera = new PerspectiveCamera(48, 1, 0.1, 2000)
    const eyes = new StreetVisibility()
    const point = new Vector3()
    const wing = new Vector3(-24, 0, 23)
    expect(eyes.update(camera).sees(wing, 1)).toBeFalse()
    eyes.update(camera, {
        point,
        yaw: Math.PI / 2,
        pitch: 0,
        length: 4.6,
        width: 1.8,
        height: 1.55,
    })
    expect(eyes.sees(wing, 1)).toBeTrue()
    expect(eyes.inFront(wing, 1)).toBeFalse()
    expect(eyes.sees(new Vector3(-100, 2, 10), 1)).toBeFalse()
    expect(eyes.tile([120, 200, 130, 210], new Vector3(125, 0, -100))).toBeTrue()
    expect(eyes.tile([120, 200, 130, 210], new Vector3(-800, 0, -100))).toBeFalse()
})
test('unmarked or individually tinted batches are left intact', () => {
    const { root, props } = scenery()
    expect(staticInstances(root)).toBeUndefined()
    root.userData.movaraStaticInstances = true
    props.setColorAt(0, props.material.color)
    expect(staticInstances(root)).toBeUndefined()
    expect(depths(props)).toEqual(places.map((p) => p[1]))
})

test('a parking space switches every primitive together, only after its model is ready', () => {
    const root = new Group()
    root.userData.movaraStaticInstances = true
    const row = new Group()
    row.position.z = -4
    root.add(row)
    row.userData.movaraParked = { model: 'CaoCao60', color: '#183a88' }
    const shells = [0, 1].map(() => {
        const m = new InstancedMesh(new BoxGeometry(), new MeshBasicMaterial(), 2)
        m.setMatrixAt(0, new Matrix4().makeTranslation(0, 0, -4))
        m.setMatrixAt(1, new Matrix4().makeTranslation(0, 0, -96))
        row.add(m)
        return m
    })
    const compact = staticInstances(root)!
    // Neither primitive casts shadows, so no extra distant copy is needed.
    expect(row.children).toHaveLength(shells.length)
    const camera = new PerspectiveCamera(60, 1, 0.1, 2000)
    const eyes = new StreetVisibility().update(camera)
    const scene = new Group()
    scene.userData.movaraVehicle = { model: 'CaoCao60', length: 4.6, width: 1.82 }
    const paint = new MeshStandardMaterial()
    paint.name = 'paint'
    scene.add(new Mesh(new BoxGeometry(), paint))
    const driver = new Mesh(new BoxGeometry(), new MeshStandardMaterial())
    driver.name = 'MovaraDriver'
    scene.add(driver)
    let generation = 0
    const parking = new ParkedVehicles(
        (model, close) => {
            expect(model).toBe('CaoCao60')
            expect(close).toBe(true)
            if (generation) return { scene, materials: { parked: (m) => m } }
        },
        () => generation,
    )
    compact(eyes, 'high', parking)
    for (const shell of shells) expect(depths(shell)).toEqual([-4, -96])
    generation++
    compact(eyes, 'high', parking)
    expect(parking.group.children.length).toBe(2)
    const high = parking.group.children.find(
        (o) => o.name === 'Parked CaoCao60 paint',
    ) as InstancedMesh
    expect(depths(high)).toEqual([-8])
    for (const shell of shells) expect(depths(shell)).toEqual([-96])
    const version = high.instanceMatrix.version
    compact(eyes, 'high', parking)
    expect(high.instanceMatrix.version).toBe(version)
    compact(eyes, 'high')
    expect(parking.group.visible).toBeFalse()
    for (const shell of shells) expect(depths(shell)).toEqual([-4, -96])
    compact(eyes, 'high', parking)
    expect(parking.group.visible).toBeTrue()
    camera.rotation.y = Math.PI
    compact(eyes.update(camera), 'high', parking)
    expect(high.visible).toBeFalse()
    expect(high.count).toBe(0)
    let freed = 0
    high.geometry.addEventListener('dispose', () => {
        freed++
    })
    paint.addEventListener('dispose', () => {
        freed++
    })
    parking.dispose()
    expect(freed).toBe(1)
    expect(parking.group.children).toHaveLength(0)
})
test('parking annotations select a catalogue entry and cannot request arbitrary files', () => {
    expect(parkedSpec({ model: '../local', color: '#abaaba' })).toBeUndefined()
    expect(parkedSpec({ model: 'CaoCao60', color: 'blue' })).toBeUndefined()
    expect(
        parkedSpec({ model: 'HigerA10', color: '#abaaba', headsign: 'a'.repeat(81) }),
    ).toBeUndefined()
})
