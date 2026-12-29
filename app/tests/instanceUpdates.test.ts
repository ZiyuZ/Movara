import { expect, test } from 'bun:test'
import { BoxGeometry, InstancedMesh, MeshBasicMaterial, StaticDrawUsage } from 'three'
import { initInstanceColors, publishBatch } from '../src/viewport/instanceUpdates'

test('only the populated prefix of a reusable actor batch becomes dirty per frame', () => {
    const mesh = new InstancedMesh(new BoxGeometry(), new MeshBasicMaterial(), 32768)
    initInstanceColors(mesh)
    const matrices = mesh.instanceMatrix
    const colors = mesh.instanceColor!
    expect(matrices.usage).toBe(StaticDrawUsage)
    for (const count of [12, 40, 3]) {
        const prior = matrices.version
        mesh.count = count
        publishBatch(mesh)
        expect(matrices.version).toBe(prior + 1)
        expect(matrices.updateRanges).toEqual([{ start: 0, count: 16 * count }])
        expect(colors.updateRanges).toEqual([{ start: 0, count: 3 * count }])
    }
    const version = matrices.version
    mesh.count = 0
    publishBatch(mesh)
    expect(matrices.version).toBe(version)
    expect(matrices.count).toBe(32768)
    mesh.dispose()
    mesh.geometry.dispose()
    mesh.material.dispose()
})
