import { useEffect, useState } from 'react'
import {
    DataTexture,
    Mesh,
    LinearFilter,
    LinearMipmapLinearFilter,
    HalfFloatType,
    LinearSRGBColorSpace,
    EquirectangularReflectionMapping,
    RepeatWrapping,
    SRGBColorSpace,
    TextureLoader,
    type Texture,
} from 'three'
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js'
import { release } from './models'
import { startLoading } from '@/store/loading'
import { growTree, species } from './foliage'

const root = import.meta.env.BASE_URL + 'assets/cc0/'
type Pbr = { diffuse: Texture; normal: Texture; rough: Texture }
export type Scans = { asphalt: DataTexture; paving: DataTexture; grass: DataTexture; wall: Pbr }
export type Skies = { day: Texture; dusk: Texture }
type Load = <T extends { dispose(): void }>(produce: () => Promise<T>) => Promise<T>

// Each library loads serially. Only decoded pixel buffers cross the worker boundary.
function textureDecoder(signal: AbortSignal) {
    const worker = new Worker(new URL('./streetTextures.worker.ts', import.meta.url), {
        type: 'module',
    })
    return {
        close: () => worker.terminate(),
        read(name: string) {
            return new Promise<DataTexture>((resolve, reject) => {
                signal.throwIfAborted()
                const cancel = () => reject(signal.reason)
                signal.addEventListener('abort', cancel, { once: true })
                worker.onerror = (e) => {
                    signal.removeEventListener('abort', cancel)
                    reject(Error(e.message))
                }
                worker.onmessage = ({
                    data: image,
                }: MessageEvent<
                    string | { data: Uint8Array | Uint16Array; width: number; height: number }
                >) => {
                    signal.removeEventListener('abort', cancel)
                    if (typeof image === 'string') return reject(Error(image))
                    const t = new DataTexture(image.data, image.width, image.height)
                    t.magFilter = LinearFilter
                    if (image.data instanceof Uint16Array) {
                        t.type = HalfFloatType
                        t.colorSpace = LinearSRGBColorSpace
                        t.minFilter = LinearFilter
                        t.flipY = true
                        t.mapping = EquirectangularReflectionMapping
                    } else {
                        t.minFilter = LinearMipmapLinearFilter
                        t.generateMipmaps = true
                        t.wrapS = t.wrapT = RepeatWrapping
                        t.anisotropy = 8
                    }
                    t.needsUpdate = true
                    resolve(t)
                }
                worker.postMessage(new URL(root + name, document.baseURI).href)
            })
        },
    }
}

async function scans(load: Load, signal: AbortSignal): Promise<Scans> {
    const loader = new TextureLoader()
    async function surface(name: string) {
        async function map(channel: string) {
            const t = await load(() => loader.loadAsync(root + name + '_' + channel + '.webp'))
            t.wrapS = t.wrapT = RepeatWrapping
            t.anisotropy = 8
            if (channel === 'Diffuse') t.colorSpace = SRGBColorSpace
            return t
        }
        return {
            diffuse: await map('Diffuse'),
            normal: await map('nor_gl'),
            rough: await map('Rough'),
        }
    }
    const decoder = textureDecoder(signal)
    try {
        return {
            asphalt: await load(() => decoder.read('worn_asphalt')),
            paving: await load(() => decoder.read('concrete_pavement_02')),
            grass: await load(() => decoder.read('grass_ground')),
            wall: await surface('concrete_wall_004'),
        }
    } finally {
        decoder.close()
    }
}
async function skies(load: Load, signal: AbortSignal): Promise<Skies> {
    const decoder = textureDecoder(signal)
    try {
        return {
            day: await load(() => decoder.read('urban_street_01.hdr')),
            dusk: await load(() => decoder.read('venice_sunset.hdr')),
        }
    } finally {
        decoder.close()
    }
}
async function streetKit(load: Load) {
    const furniture = await load(async () => {
        const { scene } = await new GLTFLoader().loadAsync(root + 'street_furniture.glb')
        return { scene, dispose: () => release(scene) }
    })
    function mesh(name: string) {
        const model = furniture.scene.getObjectByName(name)
        if (!(model instanceof Mesh)) throw new Error('Missing street prop: ' + name)
        return model
    }
    const loader = new TextureLoader()
    const color = await load(() => loader.loadAsync(root + 'wear.webp'))
    const surface = await load(() => loader.loadAsync(root + 'wear_nr.webp'))
    color.colorSpace = SRGBColorSpace
    color.anisotropy = surface.anisotropy = 8
    return {
        seat: mesh('seat'),
        utility: mesh('utility'),
        hydrant: mesh('hydrant'),
        cover: mesh('cover'),
        color,
        surface,
    }
}
export type StreetKit = Awaited<ReturnType<typeof streetKit>>

async function grove(load: Load) {
    const library = await import('@dgreenheck/ez-tree')
    const trees = []
    for (const name of species) trees.push(await load(() => growTree(library, name)))
    return trees
}

function useLibrary<T>(
    enabled: boolean,
    count: number,
    build: (load: Load, signal: AbortSignal) => Promise<T>,
) {
    const [value, set] = useState<T | null>()
    useEffect(() => {
        if (!enabled) {
            set(undefined)
            return
        }
        const progress = startLoading('Loading 3D assets', count)
        const resources: { dispose(): void }[] = []
        const abort = new AbortController()
        const close = () => {
            abort.abort()
            for (const r of resources.splice(0)) r.dispose()
            progress.finish()
        }
        build(async (producer) => {
            await new Promise(requestAnimationFrame)
            if (abort.signal.aborted) throw new Error('Cancelled')
            const item = await producer()
            if (abort.signal.aborted) {
                item.dispose()
                throw new Error('Cancelled')
            }
            resources.push(item)
            progress.advance()
            return item
        }, abort.signal)
            .then((result) => {
                if (!abort.signal.aborted) set(result)
            })
            .catch((error) => {
                if (!abort.signal.aborted) {
                    console.warn('Street asset load failed', error)
                    set(null)
                }
                close()
            })
            .finally(progress.finish)
        return close
    }, [enabled, count, build])
    return enabled ? value : null
}
export function useStreetAssets(detailed: boolean, needTrees: boolean, hdr: boolean) {
    const textures = useLibrary(detailed, 6, scans)
    const environments = useLibrary(hdr, 2, skies)
    const kit = useLibrary(hdr, 3, streetKit)
    const trees = useLibrary(needTrees, species.length, grove)
    return {
        kit: kit ?? undefined,
        scans: textures ?? undefined,
        skies: environments ?? undefined,
        trees: trees ?? undefined,
        settled:
            kit !== undefined &&
            textures !== undefined &&
            environments !== undefined &&
            trees !== undefined,
    }
}
