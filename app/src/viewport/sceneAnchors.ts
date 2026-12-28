import { Vector3, type Matrix4 } from 'three'

export type SceneAnchor =
    | { movara: 'tree'; radius: number; height: number; yaw: number; species: number; tint: string }
    | { movara: 'lamp'; radius: number; yaw: number; intensity: number }

/**
 * Read dense point layers from scene extras. Positions are glTF local
 * coordinates, with the same root transform and yaw convention as node
 * markers. The callback can copy the position or immediately bake it.
 */
export function sceneAnchors(
    input: unknown,
    matrix: Matrix4,
    emit: (marker: SceneAnchor, p: Vector3) => void,
) {
    if (!input || typeof input !== 'object') return
    const point = new Vector3()
    const layer = input as { trees?: unknown; lamps?: unknown }
    if (Array.isArray(layer.trees)) {
        for (const row of layer.trees) {
            if (!Array.isArray(row) || row.length !== 8) continue
            const [x, y, z, radius, height, yaw, species, tint] = row
            if (
                ![x, y, z, radius, height, yaw].every(Number.isFinite) ||
                !Number.isSafeInteger(species) ||
                species < 0 ||
                radius <= 0 ||
                height <= 0 ||
                typeof tint !== 'string' ||
                !/^#[a-f0-9]{6}$/i.test(tint)
            )
                continue
            emit(
                { movara: 'tree', radius, height, yaw, species, tint },
                point.set(x, y, z).applyMatrix4(matrix),
            )
        }
    }
    if (Array.isArray(layer.lamps)) {
        for (const row of layer.lamps) {
            if (!Array.isArray(row) || row.length !== 6 || !row.every(Number.isFinite)) continue
            const [x, y, z, radius, yaw, intensity] = row
            if (radius <= 0 || intensity < 0) continue
            emit(
                { movara: 'lamp', radius, yaw, intensity },
                point.set(x, y, z).applyMatrix4(matrix),
            )
        }
    }
}

// Endpoints of the long axis in glTF XZ, width, roof and optional base elevation.
// Keep the actual building footprints when a tile also contains roads,
// trees and many other buildings with the same material.
export function sceneRoofs(input: unknown, matrix: Matrix4) {
    const roofs: import('./skyVisibility').Building[] = []
    if (!Array.isArray(input)) return roofs
    const start = new Vector3()
    const end = new Vector3()
    const side = new Vector3()
    const ground = new Vector3().setFromMatrixPosition(matrix).y
    for (const row of input) {
        if (!Array.isArray(row) || (row.length !== 6 && row.length !== 7) || !row.every(Number.isFinite)) continue
        const [x, z, u, v, width, top, base = 0] = row
        const length = Math.hypot(u - x, v - z)
        if (length < 0.1 || width <= 0 || top <= base) continue
        start.set(x, top, z).applyMatrix4(matrix)
        end.set(u, top, v).applyMatrix4(matrix)
        side.set(x - ((v - z) * width) / length, top, z + ((u - x) * width) / length).applyMatrix4(
            matrix,
        )
        const w = start.distanceTo(end)
        const d = start.distanceTo(side)
        const height = start.y - ground
        if (!(w > 0 && d > 0 && height > 0 && Number.isFinite(w + d + height))) continue
        roofs.push({
            x: (start.x + end.x) / 2,
            z: (start.z + end.z) / 2,
            w,
            d,
            a: Math.atan2(start.z - end.z, end.x - start.x),
            height,
            ...(base ? { base: base * height / top } : {}),
        })
    }
    return roofs
}
