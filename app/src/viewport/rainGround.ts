// Bucket only the road triangles. A rain impact samples the highest surface
// under the drop, including bridge decks, kerbs and raised paving.
export function rainGround(p: Float32Array, floor: number) {
    const tiles = new Map<number, number[]>()
    const key = (x: number, z: number) => x + z * 1048576
    let ready = false
    function build() {
        for (let i = 0; i < p.length; i += 9) {
            const x = p[i],
                z = p[i + 2],
                bx = p[i + 3],
                bz = p[i + 5],
                cx = p[i + 6],
                cz = p[i + 8]
            const left = Math.floor(Math.min(x, bx, cx) / 8),
                right = Math.floor(Math.max(x, bx, cx) / 8)
            const top = Math.floor(Math.min(z, bz, cz) / 8),
                bottom = Math.floor(Math.max(z, bz, cz) / 8)
            for (let v = top; v <= bottom; v++) {
                for (let u = left; u <= right; u++) {
                    const k = key(u, v)
                    const indices = tiles.get(k)
                    if (indices) indices.push(i)
                    else tiles.set(k, [i])
                }
            }
        }
        ready = true
    }
    return (x: number, z: number) => {
        if (!ready) build()
        const indices = tiles.get(key(Math.floor(x / 8), Math.floor(z / 8)))
        if (!indices) return floor
        let height = floor
        for (const i of indices) {
            const ax = p[i],
                az = p[i + 2]
            const bx = p[i + 3] - ax,
                bz = p[i + 5] - az,
                cx = p[i + 6] - ax,
                cz = p[i + 8] - az
            const area = bx * cz - cx * bz
            if (Math.abs(area) < 1e-7) continue
            const u = ((x - ax) * cz - (z - az) * cx) / area
            if (u < 0 || u > 1) continue
            const v = ((z - az) * bx - (x - ax) * bz) / area
            if (v >= 0 && u + v <= 1)
                height = Math.max(height, p[i + 1] * (1 - u - v) + p[i + 4] * u + p[i + 7] * v)
        }
        return height
    }
}
