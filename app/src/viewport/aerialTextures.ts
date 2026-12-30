import { demo, packageFile } from '@/wasm/transport'
import { SRGBColorSpace, Texture } from 'three'

async function decode(path: string, signal: AbortSignal) {
    const reply = demo && path.startsWith('packages/')
        ? await packageFile(path, signal)
        : await fetch(path, { signal })
    if (!reply.ok) throw Error(reply.statusText)
    const pixels = await createImageBitmap(await reply.blob(), { imageOrientation: 'flipY' })
    if (signal.aborted) {
        pixels.close()
        signal.throwIfAborted()
    }
    const image = new Texture(pixels)
    image.flipY = false
    image.colorSpace = SRGBColorSpace
    image.anisotropy = 4
    image.needsUpdate = true
    return image
}

// The map and street layers coexist through camera transitions. They share the
// overview and the in-flight decode. Only the map requests high resolution tiles.
export function aerialTextures(load = decode) {
    type Entry = { users: number; abort: AbortController; ready: ReturnType<typeof decode> }
    const entries = new Map<string, Entry>()
    return (path: string) => {
        let entry = entries.get(path)
        if (!entry) {
            const abort = new AbortController()
            entry = { users: 0, abort, ready: load(path, abort.signal) }
            entries.set(path, entry)
            const created = entry
            entry.ready.catch(() => {
                if (entries.get(path) === created) entries.delete(path)
            })
        }
        const resource = entry
        resource.users++
        let released = false
        return {
            ready: resource.ready,
            release() {
                if (released) return
                released = true
                if (--resource.users) return
                if (entries.get(path) === resource) entries.delete(path)
                resource.abort.abort()
                void resource.ready.then((image) => {
                    image.dispose()
                    image.image.close()
                }, () => {})
            },
        }
    }
}

export const acquireAerial = aerialTextures()
