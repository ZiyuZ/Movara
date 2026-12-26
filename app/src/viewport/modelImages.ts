import { ImageBitmapLoader, Texture } from 'three'
import type { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js'

// A GLB can contain dozens of embedded atlases. Decode them off-thread without
// a blob URL + second fetch for each. Three owns samplers, UVs and colour spaces.
export async function parseModel(loader: GLTFLoader, bytes: ArrayBuffer, signal: AbortSignal) {
    let worker: Worker | undefined
    let stopped = false
    const jobs = new Map<
        number,
        { resolve: (value: ImageBitmap) => void; reject: (error: Error) => void }
    >()
    function stop() {
        stopped = true
        worker?.terminate()
        for (const job of jobs.values()) job.reject(Error('Bitmap decoder stopped'))
        jobs.clear()
    }
    function decode(id: number, mime: string, bytes: ArrayBuffer) {
        return new Promise<ImageBitmap>((resolve, reject) => {
            if (stopped) throw Error('Bitmap decoder stopped')
            signal.throwIfAborted()
            if (!worker) {
                worker = new Worker(new URL('./modelImages.worker.ts', import.meta.url), {
                    type: 'module',
                })
                worker.onerror = stop
                worker.onmessage = ({ data }) => {
                    const job = jobs.get(data.id)
                    jobs.delete(data.id)
                    if (data.error) job?.reject(Error(data.error))
                    else job?.resolve(data.bitmap)
                }
            }
            jobs.set(id, { resolve, reject })
            worker.postMessage({ id, mime, bytes }, [bytes])
        })
    }
    loader.register((parser) => {
        const original = parser.loadImageSource.bind(parser)
        const images = new Map<number, Promise<ImageBitmap>>()
        parser.loadImageSource = async (id, source) => {
            const { bufferView, mimeType } = parser.json.images[id]
            if (!(source instanceof ImageBitmapLoader) || bufferView === undefined)
                return original(id, source)
            let pending = images.get(id)
            if (!pending) {
                // Request our own slice. Transferring the parser's cached view
                // would detach it for other consumers of the same buffer.
                pending = parser
                    .loadBufferView(bufferView)
                    .then((bytes) => decode(id, mimeType, bytes))
                images.set(id, pending)
            }
            const texture = new Texture(await pending)
            texture.needsUpdate = true
            return texture
        }
        return { name: 'EmbeddedBitmap' }
    })
    signal.addEventListener('abort', stop)
    try {
        return await loader.parseAsync(bytes, '')
    } finally {
        signal.removeEventListener('abort', stop)
        stop()
    }
}
