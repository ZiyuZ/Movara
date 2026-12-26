import type { RoadSummary, ProfileGuide } from '@/generated'
import { fixedKnot } from './ProfileChart'

type Raster = { canvas: HTMLCanvasElement; heights?: Float32Array }
type Cloud = { positions: Float32Array; colors: Float32Array }
export type Reference = {
    name: string
    width: number
    height: number
    x: number
    y: number
    rotation: number
    opacity: number
    visible: boolean
    datum: number
    data: Raster | Cloud
}

function raster(width: number, height: number) {
    const canvas = document.createElement('canvas')
    canvas.width = width
    canvas.height = height
    return canvas
}
async function tiff(file: File) {
    const { fromBlob } = await import('geotiff')
    const source = await fromBlob(file)
    const im = await source.getImage()
    if (im.getWidth() * im.getHeight() > 32_000_000) throw Error('Reference too large')
    const [dx, dy] = im.getResolution()
    const [x0, y0, x1, y1] = im.getBoundingBox()
    const keys = im.getGeoKeys()
    if (
        dx <= 0 ||
        dy >= 0 ||
        keys?.GTModelTypeGeoKey === 2 ||
        (keys?.ProjLinearUnitsGeoKey && keys.ProjLinearUnitsGeoKey !== 9001) ||
        ![dx, dy, x0, y0, x1, y1].every(Number.isFinite)
    )
        throw Error('Use north-up metric GeoTIFF')
    const scale = Math.min(1, 2048 / Math.max(im.getWidth(), im.getHeight()))
    const width = Math.max(1, Math.round(im.getWidth() * scale)),
        height = Math.max(1, Math.round(im.getHeight() * scale))
    const canvas = raster(width, height),
        ctx = canvas.getContext('2d')!,
        image = ctx.createImageData(width, height)
    const opts = { width, height, interleave: true as const }
    let heights: Float32Array | undefined
    if (im.getSamplesPerPixel() === 1) {
        const values = await im.readRasters({ ...opts, samples: [0] })
        const nodata = im.getGDALNoData()
        heights = Float32Array.from(values)
        let min = Infinity,
            max = -Infinity
        for (let i = 0; i < heights.length; i++) {
            const z = heights[i]
            if (!Number.isFinite(z) || z === nodata) heights[i] = NaN
            else {
                min = Math.min(min, z)
                max = Math.max(max, z)
            }
        }
        if (!Number.isFinite(min)) throw Error('Empty terrain')
        heights.forEach((z, i) => {
            if (!Number.isFinite(z)) return
            const f = (z - min) / (max - min || 1)
            image.data.set([65 + 162 * f, 113 + 86 * f, 136 + 34 * f, 255], i * 4)
        })
    } else {
        const rgb = await im.readRGB(opts)
        for (let i = 0; i < width * height; i++)
            image.data.set([rgb[i * 3], rgb[i * 3 + 1], rgb[i * 3 + 2], 255], i * 4)
    }
    ctx.putImageData(image, 0, 0)
    return {
        x: (x0 + x1) / 2,
        y: (y0 + y1) / 2,
        width: x1 - x0,
        height: y1 - y0,
        data: { canvas, heights },
    }
}
async function cloud(file: File) {
    const loader = file.name.toLowerCase().endsWith('.ply')
        ? new (await import('three/addons/loaders/PLYLoader.js')).PLYLoader()
        : new (await import('three/addons/loaders/XYZLoader.js')).XYZLoader()
    const url = URL.createObjectURL(file)
    const geometry = await loader.loadAsync(url).finally(() => URL.revokeObjectURL(url))
    try {
        const attr = geometry.getAttribute('position'),
            color = geometry.getAttribute('color')
        if (!attr?.count) throw Error('Empty reference')
        geometry.computeBoundingBox()
        const { min, max } = geometry.boundingBox!
        const x = (min.x + max.x) / 2,
            y = (min.y + max.y) / 2,
            width = max.x - min.x,
            height = max.y - min.y
        if (![x, y, min.z, max.z].every(Number.isFinite) || !width || !height)
            throw Error('Empty reference')
        const stride = Math.ceil(attr.count / 400000),
            count = Math.ceil(attr.count / stride)
        const positions = new Float32Array(count * 3),
            colors = new Float32Array(count * 3)
        for (let i = 0, j = 0; i < attr.count; i += stride, j += 3) {
            const intensity = 0.3 + (0.7 * (attr.getZ(i) - min.z)) / (max.z - min.z || 1)
            positions.set(
                [(attr.getX(i) - x) / width, attr.getZ(i), -(attr.getY(i) - y) / height],
                j,
            )
            colors.set(
                color
                    ? [color.getX(i), color.getY(i), color.getZ(i)]
                    : [0.42 * intensity, 0.77 * intensity, intensity],
                j,
            )
        }
        return { x, y, width, height, data: { positions, colors } }
    } finally {
        geometry.dispose()
    }
}
export async function loadReference(file: File): Promise<Reference> {
    if (file.size > 64 * 1024 * 1024) throw Error('Reference too large')
    const common = { name: file.name, rotation: 0, visible: true, opacity: 0.75, datum: 0 }
    if (/\.tiff?$/i.test(file.name)) return { ...common, ...(await tiff(file)) }
    if (/\.(ply|xyz)$/i.test(file.name)) return { ...common, ...(await cloud(file)) }
    const image = await createImageBitmap(file)
    const width = Math.min(4096, image.width),
        height = Math.max(1, Math.round((width * image.height) / image.width))
    if (height > 4096) {
        image.close()
        throw Error('Reference too large')
    }
    const canvas = raster(width, height)
    canvas.getContext('2d')!.drawImage(image, 0, 0, width, height)
    image.close()
    return { ...common, x: 0, y: 0, width: 200, height: (200 * height) / width, data: { canvas } }
}

export function terrainProfile(
    layer: Reference,
    road: RoadSummary,
): ProfileGuide['points'] | undefined {
    if (
        !road.profile ||
        road.path.length < 2 ||
        road.length <= 0 ||
        !('canvas' in layer.data) ||
        !layer.data.heights
    )
        return
    const {
        canvas: { width: w, height: h },
        heights,
    } = layer.data
    const guide = road.profile
    const a = (layer.rotation * Math.PI) / 180,
        c = Math.cos(a),
        s = Math.sin(a)
    let changed = false
    const result: ProfileGuide['points'] = []
    for (const [i, p] of guide.points.entries()) {
        if (fixedKnot(guide, i)) {
            result.push(p)
            continue
        }
        const index = (p[0] / road.length) * (road.path.length - 1),
            j = Math.min(road.path.length - 2, Math.floor(index)),
            f = index - j
        const x = (1 - f) * road.path[j].x + f * road.path[j + 1].x - layer.x
        const y = (1 - f) * road.path[j].y + f * road.path[j + 1].y - layer.y
        const u = Math.floor((0.5 + (c * x + s * y) / layer.width) * w),
            v = Math.floor((0.5 - (-s * x + c * y) / layer.height) * h)
        if (u < 0 || v < 0 || u >= w || v >= h || !Number.isFinite(heights[v * w + u])) return
        const z = +(heights[v * w + u] + layer.datum).toFixed(3)
        if (z !== p[1]) changed = true
        result.push([p[0], z, p[2]])
    }
    return changed ? result : undefined
}
