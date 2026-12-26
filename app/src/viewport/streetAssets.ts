import { useEffect, useState } from 'react'
import {
    DataTexture,
    LinearFilter,
    LinearMipmapLinearFilter,
    ImageLoader,
    EquirectangularReflectionMapping,
    RepeatWrapping,
    SRGBColorSpace,
    TextureLoader,
    type Texture,
} from 'three'
import { HDRLoader } from 'three/addons/loaders/HDRLoader.js'
import { startLoading } from '@/store/loading'
import { growTree, species } from './foliage'

const root = import.meta.env.BASE_URL + 'assets/cc0/'
type Pbr = { diffuse: Texture; normal: Texture; rough: Texture }
export type Scans = { asphalt: DataTexture; paving: DataTexture; grass: DataTexture; wall: Pbr }
export type Skies = { day: Texture; dusk: Texture }
type Load = <T extends { dispose(): void }>(produce: () => Promise<T>) => Promise<T>

async function scans(load: Load): Promise<Scans> {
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
    // Pack normal XY, roughness and monochrome albedo into RGBA. Retain only the channels used
    // by the material so cascades, headlamps and sky fit the 16-sampler limit.
    async function groundMap(name: string) {
        const loader = new ImageLoader()
        const size = 1024
        const context = new OffscreenCanvas(size, size).getContext('2d', {
            willReadFrequently: true,
        })!
        context.translate(0, size)
        context.scale(1, -1)
        const pixels = new Uint8Array(size * size * 4)
        for (const channel of ['nor_gl', 'Rough', 'Diffuse']) {
            const image = await loader.loadAsync(root + name + '_' + channel + '.webp')
            context.drawImage(image, 0, 0, size, size)
            const { data } = context.getImageData(0, 0, size, size)
            if (channel === 'nor_gl') pixels.set(data)
            else {
                const diffuse = channel === 'Diffuse'
                for (let i = 0; i < data.length; i += 4)
                    pixels[i + (diffuse ? 3 : 2)] = data[i + (diffuse ? 1 : 0)]
            }
            await new Promise(requestAnimationFrame)
        }
        const t = new DataTexture(pixels, size, size)
        t.minFilter = LinearMipmapLinearFilter
        t.magFilter = LinearFilter
        t.generateMipmaps = true
        t.wrapS = t.wrapT = RepeatWrapping
        t.anisotropy = 8
        t.needsUpdate = true
        return t
    }
    return {
        asphalt: await load(() => groundMap('worn_asphalt')),
        paving: await load(() => groundMap('concrete_pavement_02')),
        grass: await load(() => groundMap('grass_ground')),
        wall: await surface('concrete_wall_004'),
    }
}
async function skies(load: Load): Promise<Skies> {
    const loader = new HDRLoader()
    async function probe(name: string) {
        const t = await load(() => loader.loadAsync(root + name + '.hdr'))
        // The WebGPU environment node caches a PMREM per equirectangular texture.
        t.mapping = EquirectangularReflectionMapping
        return t
    }
    return { day: await probe('urban_street_01'), dusk: await probe('venice_sunset') }
}
async function grove(load: Load) {
    const library = await import('@dgreenheck/ez-tree')
    const trees = []
    for (const name of species) trees.push(await load(() => growTree(library, name)))
    return trees
}

function useLibrary<T>(enabled: boolean, count: number, build: (load: Load) => Promise<T>) {
    const [value, set] = useState<T | null>()
    useEffect(() => {
        if (!enabled) {
            set(undefined)
            return
        }
        const progress = startLoading('Loading 3D assets', count)
        const resources: { dispose(): void }[] = []
        let closed = false
        const close = () => {
            closed = true
            for (const r of resources.splice(0)) r.dispose()
            progress.finish()
        }
        build(async (producer) => {
            await new Promise(requestAnimationFrame)
            if (closed) throw new Error('Cancelled')
            const item = await producer()
            if (closed) {
                item.dispose()
                throw new Error('Cancelled')
            }
            resources.push(item)
            progress.advance()
            return item
        })
            .then((result) => {
                if (!closed) set(result)
            })
            .catch((error) => {
                if (!closed) {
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
    const trees = useLibrary(needTrees, species.length, grove)
    return {
        scans: textures ?? undefined,
        skies: environments ?? undefined,
        trees: trees ?? undefined,
        settled: textures !== undefined && environments !== undefined && trees !== undefined,
    }
}
