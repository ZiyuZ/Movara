import { expect, test } from 'bun:test'
import { CameraSequence } from '../src/lib/cameraSequence'

const eye = { x: -2, y: 0, z: 2 }
const target = { x: 0, y: 1, z: 2 }
const shots = [
    { label: 'Start', duration_s: 4, scene_time_s: 9, eye, target, end_eye: { ...eye, x: 4 } },
    { label: 'End', duration_s: 6, scene_time_s: 2, eye, target, end_target: { ...target, z: 8 } },
]

test('camera cuts and the scenery timeline seek together in either direction', () => {
    const film = new CameraSequence('Demo', shots)
    expect(film.sceneTime).toBe(9)
    film.advance(2)
    expect(film.eye).toEqual({ x: 1, y: 0, z: 2 })
    expect(film.target).toEqual(target)
    expect(film.sceneTime).toBe(11)
    film.advance(2)
    expect(film.shot.label).toBe('End')
    expect(film.sceneTime).toBe(2)
    expect(film.eye).toEqual(eye)
    film.seek(7)
    expect(film.target.z).toBe(5)
    expect(film.sceneTime).toBe(5)
    film.seek(-1)
    expect(film.shot.label).toBe('Start')
    expect(film.sceneTime).toBe(9)
    expect(eye.x).toBe(-2)
    expect(target.z).toBe(2)
})

test('the viewer can pause, seek while paused, finish and replay locally', () => {
    const film = new CameraSequence('Demo', shots)
    film.toggle()
    film.advance(3)
    expect(film.time).toBe(0)
    film.seek(8)
    expect(film.playing).toBe(false)
    film.toggle()
    film.advance(7)
    expect(film.time).toBe(10)
    expect(film.playing).toBe(false)
    expect(film.target.z).toBe(8)
    film.toggle()
    expect(film.time).toBe(0)
    expect(film.playing).toBe(true)
})
