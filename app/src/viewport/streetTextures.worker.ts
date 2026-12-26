import { HDRLoader } from 'three/addons/loaders/HDRLoader.js'

async function read(url: string) {
    const response = await fetch(url)
    if (!response.ok) throw Error('Unavailable texture: ' + url)
    return response
}

// The ground shader shares one sampler for normal XY, roughness and albedo.
async function pack(url: string) {
    const size = 1024
    const canvas = new OffscreenCanvas(size, size)
    const context = canvas.getContext('2d', { willReadFrequently: true })
    if (!context) throw Error('Missing texture canvas')
    context.translate(0, size)
    context.scale(1, -1)
    const pixels = new Uint8Array(size * size * 4)
    for (const channel of ['nor_gl', 'Rough', 'Diffuse']) {
        const response = await read(url + '_' + channel + '.webp')
        const image = await createImageBitmap(await response.blob())
        try {
            context.drawImage(image, 0, 0, size, size)
        } finally {
            image.close()
        }
        const { data } = context.getImageData(0, 0, size, size)
        if (channel === 'nor_gl') pixels.set(data)
        else {
            const diffuse = channel === 'Diffuse'
            for (let i = 0; i < data.length; i += 4)
                pixels[i + (diffuse ? 3 : 2)] = data[i + (diffuse ? 1 : 0)]
        }
    }
    return { data: pixels, width: size, height: size }
}

self.onmessage = async ({ data: url }: MessageEvent<string>) => {
    try {
        const image = url.endsWith('.hdr')
            ? new HDRLoader().parse(await (await read(url)).arrayBuffer())
            : await pack(url)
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
