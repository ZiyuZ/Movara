// The plate atlas and passenger information signs must select the same row.
export const variantFor = (id: number) => Math.imul(id, 0x9e3779b1) >>> 0

// Spawn streams can repeat every 4 or 12 walkers. Use the high bits so a
// platform served by the same stream does not get one repeated silhouette.
export const walkerIndex = (id: number, count: number) =>
    Math.floor((variantFor(id) * count) / 0x100000000)
