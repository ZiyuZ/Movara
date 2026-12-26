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
import { downloads } from '@/store/downloads'
import { species } from './foliage'

const root = 'assets/cc0/'
const surfaceMaps = (name: string) =>
    ['nor_gl', 'Rough', 'Diffuse'].map((c) => root + name + '_' + c + '.webp')
const scanFiles = [
    'worn_asphalt',
    'concrete_pavement_02',
    'grass_ground',
    'concrete_wall_004',
].flatMap(surfaceMaps)
const skyFiles = ['urban_street_01.hdr', 'venice_sunset.hdr'].map((x) => root + x)
const propFiles = ['street_furniture.glb', 'wear.webp', 'wear_nr.webp'].map((x) => root + x)
const treeFiles = species.map((_, i) => 'assets/trees/' + i + '.glb')
type Read = ReturnType<typeof downloads>['read']

async function texture(read: Read, path: string) {
    const url = URL.createObjectURL(new Blob([await read(path)], { type: 'image/webp' }))
    try {
        return await new TextureLoader().loadAsync(url)
    } finally {
        URL.revokeObjectURL(url)
    }
}
type Pbr = { diffuse: Texture; normal: Texture; rough: Texture }
export type Scans = { asphalt: DataTexture; paving: DataTexture; grass: DataTexture; wall: Pbr }
export type Skies = { day: Texture; dusk: Texture }
type Load = <T extends { dispose(): void }>(produce: () => Promise<T>) => Promise<T>

// Transfer encoded files to the decoder and receive packed pixels without cloning.
function textureDecoder(signal: AbortSignal, download: Read) {
    let worker: Worker | undefined
    return {
        close: () => worker?.terminate(),
        async read(paths: string[]) {
            const buffers = await Promise.all(paths.map(download))
            return new Promise<DataTexture>((resolve, reject) => {
                signal.throwIfAborted()
                worker ??= new Worker(new URL('./streetTextures.worker.ts', import.meta.url), {
                    type: 'module',
                })
                const timeout = setTimeout(() => fail(Error('Texture decoder timed out')), 30000)
                const cancel = () => fail(signal.reason)
                function cleanup() {
                    clearTimeout(timeout)
                    signal.removeEventListener('abort', cancel)
                }
                function fail(error: unknown) {
                    cleanup()
                    reject(error)
                }
                signal.addEventListener('abort', cancel, { once: true })
                worker.onerror = (e) => fail(Error(e.message))
                worker.onmessage = ({
                    data: image,
                }: MessageEvent<
                    string | { data: Uint8Array | Uint16Array; width: number; height: number }
                >) => {
                    cleanup()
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
                worker.postMessage(buffers, buffers)
            })
        },
    }
}

async function scans(load: Load, read: Read, signal: AbortSignal): Promise<Scans> {
    async function surface(name: string) {
        async function map(channel: string) {
            const t = await load(() => texture(read, root + name + '_' + channel + '.webp'))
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
    const decoder = textureDecoder(signal, read)
    try {
        return {
            asphalt: await load(() => decoder.read(surfaceMaps('worn_asphalt'))),
            paving: await load(() => decoder.read(surfaceMaps('concrete_pavement_02'))),
            grass: await load(() => decoder.read(surfaceMaps('grass_ground'))),
            wall: await surface('concrete_wall_004'),
        }
    } finally {
        decoder.close()
    }
}
async function skies(load: Load, read: Read, signal: AbortSignal): Promise<Skies> {
    const decoder = textureDecoder(signal, read)
    try {
        return {
            day: await load(() => decoder.read([skyFiles[0]])),
            dusk: await load(() => decoder.read([skyFiles[1]])),
        }
    } finally {
        decoder.close()
    }
}
async function streetKit(load: Load, read: Read) {
    const furniture = await load(async () => {
        const { scene } = await new GLTFLoader().parseAsync(await read(propFiles[0]), '')
        return { scene, dispose: () => release(scene) }
    })
    function mesh(name: string) {
        const model = furniture.scene.getObjectByName(name)
        if (!(model instanceof Mesh)) throw new Error('Missing street prop: ' + name)
        return model
    }
    const color = await load(() => texture(read, propFiles[1]))
    const surface = await load(() => texture(read, propFiles[2]))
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

async function grove(load: Load, read: Read) {
    const trees = []
    for (const path of treeFiles) {
        trees.push(
            await load(async () => {
                const { scene } = await new GLTFLoader().parseAsync(await read(path), '')
                const part = (name: string) => {
                    const mesh = scene.getObjectByName(name)
                    if (!(mesh instanceof Mesh)) throw Error('Missing tree part: ' + name)
                    return mesh
                }
                const mapped = (name: string) => {
                    const mesh = part(name)
                    const map: Texture = mesh.material.map
                    map.anisotropy = 4
                    return { geometry: mesh.geometry, map }
                }
                return {
                    wood: mapped('wood'),
                    leaf: mapped('leaf'),
                    far: part('far').geometry,
                    trunk: part('trunk').geometry,
                    dispose: () => release(scene),
                }
            }),
        )
    }
    return trees
}

function useLibrary<T>(
    enabled: boolean,
    files: string[],
    count: number,
    build: (load: Load, read: Read, signal: AbortSignal) => Promise<T>,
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
        const transfer = downloads(abort.signal, files)
        const close = () => {
            abort.abort()
            for (const r of resources.splice(0)) r.dispose()
            progress.finish()
        }
        build(
            async (producer) => {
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
            },
            transfer.read,
            abort.signal,
        )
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
            .finally(() => {
                transfer.finish()
                progress.finish()
            })
        return close
    }, [enabled, files, count, build])
    return enabled ? value : null
}
export function useStreetAssets(detailed: boolean, needTrees: boolean, hdr: boolean) {
    const textures = useLibrary(detailed, scanFiles, 6, scans)
    const environments = useLibrary(hdr, skyFiles, 2, skies)
    const kit = useLibrary(hdr, propFiles, 3, streetKit)
    const trees = useLibrary(needTrees, treeFiles, species.length, grove)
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
