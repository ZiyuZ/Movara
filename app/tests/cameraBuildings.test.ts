import { test, expect } from 'bun:test'
import { Matrix4, Vector3 } from 'three'
import { cameraBuildings } from '../src/viewport/cameraBuildings'
import { sceneRoofs } from '../src/viewport/sceneAnchors'

const office = { x: 4, z: 2, a: 0, w: 8, d: 6, height: 18 }
const outside = new Vector3(-8, 5, 2)

test('orbit moves a buried eye towards the subject and leaves clear views unchanged', () => {
    const city = cameraBuildings([office], 0)
    const eye = new Vector3(7, 5, 2)
    city.orbit(eye, outside)
    expect(eye.x).toBeCloseTo(-0.56)
    expect(eye.y).toBe(5)
    city.orbit(eye, outside)
    expect(eye.x).toBeCloseTo(-0.56)
    const high = new Vector3(4, 35, 2)
    city.orbit(high, new Vector3(4, 0, 2))
    expect(high.y).toBe(35)
    const chase = new Vector3(14, 5, 2)
    city.orbit(chase, outside, true)
    expect(chase.x).toBeCloseTo(-0.56)
})

test('a fast fly camera cannot tunnel through a building and can slide, reverse or pass underneath', () => {
    const city = cameraBuildings([office], 0)
    const eye = outside.clone()
    city.move(eye, new Vector3(100, 2, 1))
    expect(eye.x).toBeCloseTo(-0.56)
    expect(eye.y).toBeCloseTo(7)
    expect(eye.z).toBeCloseTo(3)
    city.move(eye, new Vector3(-2, 0, 0))
    expect(eye.x).toBeCloseTo(-2.56)
    eye.set(-10, -2, 2)
    city.move(eye, new Vector3(30, 0, 0))
    expect(eye.x).toBe(20)
})

test('a rotated raised wing preserves the passage at street level after recentering', () => {
    const boxes = sceneRoofs([[0, 0, 0, -10, 4, 18, 6]], new Matrix4().makeTranslation(5, -4, 5))
    const city = cameraBuildings(boxes, -4)
    const eye = new Vector3(-5, -2, 0)
    city.move(eye, new Vector3(20, 0, 0))
    expect(eye.x).toBe(15)
    eye.y = 5
    city.move(eye, new Vector3(-20, 0, 0))
    expect(eye.x).toBeCloseTo(7.56)
    eye.set(5, 10, 0)
    city.orbit(eye, new Vector3(5, -6, 0))
    // An open passage has an exit below the raised wing.
    expect(eye.y).toBeCloseTo(1.91)
    const stacked = cameraBuildings([...boxes, { ...boxes[0], base: 0, height: 7 }], -4)
    eye.set(5, 10, 0)
    stacked.orbit(eye, new Vector3(5, -6, 0))
    expect(eye.y).toBeCloseTo(14.56)
})
