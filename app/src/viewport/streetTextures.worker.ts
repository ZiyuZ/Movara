import { HDRLoader } from 'three/addons/loaders/HDRLoader.js'

// The ground shader shares one sampler for normal XY, roughness and albedo.
async function pack(files: ArrayBuffer[]) {
    const size = 1024
    const canvas = new OffscreenCanvas(size, size)
    const context = canvas.getContext('2d', { willReadFrequently: true })
    if (!context) throw Error('Missing texture canvas')
    context.translate(0, size)
    context.scale(1, -1)
    const pixels = new Uint8Array(size * size * 4)
    for (const [channel, file] of files.entries()) {
        const image = await createImageBitmap(new Blob([file]))
        try {
            context.drawImage(image, 0, 0, size, size)
        } finally {
            image.close()
        }
        const { data } = context.getImageData(0, 0, size, size)
        if (channel === 0) pixels.set(data)
        else {
            const diffuse = channel === 2
            for (let i = 0; i < data.length; i += 4)
                pixels[i + (diffuse ? 3 : 2)] = data[i + (diffuse ? 1 : 0)]
        }
    }
    return { data: pixels, width: size, height: size }
}

self.onmessage = async ({ data: files }: MessageEvent<ArrayBuffer[]>) => {
    try {
        const image = files.length === 1 ? new HDRLoader().parse(files[0]) : await pack(files)
        if (!image.data) throw Error('Empty texture')
        self.postMessage(
            { data: image.data, width: image.width, height: image.height },
            {
                transfer: [image.data.buffer],
            },
        )
    } catch (error) {
        self.postMessage(String(error))
    }
}
