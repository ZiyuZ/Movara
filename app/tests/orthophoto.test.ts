import { expect, test } from 'bun:test'
import { projectKey, validOrthophoto } from '../src/lib/orthophoto'

const ortho = {
    file: 'aerial.webp',
    bounds: [0, 0, 128, 128],
    metresPerPixel: 1,
    source: 'Example',
    acquired: '2025-01-01',
    credit: 'Example',
    sourceResolution: 10,
    syntheticDetail: true,
    tileSize: 64,
    tiles: [{ file: 'aerial_0_0.webp', x: 0, y: 0 }],
}

test('match project and imagery stems, including mixed separators', () => {
    expect(projectKey('West Hub')).toBe(projectKey('West_Hub.movara.json'))
    expect(projectKey('West Hub')).toBe(projectKey('west-hub'))
    expect(validOrthophoto(ortho)).toBe(true)
})

test('basemaps reject out of bounds coordinates and paths beyond the asset folder', () => {
    for (const file of ['//example.net/aerial.webp', '../x.webp', 'aerial%2Ffake.webp', 'aerial.bin'])
        expect(validOrthophoto({ ...ortho, file })).toBe(false)
    const tiles = [{ ...ortho.tiles[0], x: ortho.bounds[2] }]
    expect(validOrthophoto({ ...ortho, tiles })).toBe(false)
    expect(validOrthophoto({ ...ortho, tileSize: 0 })).toBe(false)
    expect(validOrthophoto({ ...ortho, bounds: [0, 0, 10, NaN] })).toBe(false)
})
