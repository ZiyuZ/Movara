import { useEffect, useState } from 'react'
import {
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
export type Scans = { asphalt: Pbr; paving: Pbr; grass: Pbr; wall: Pbr }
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
    return {
        asphalt: await surface('worn_asphalt'),
        paving: await surface('concrete_pavement_02'),
        grass: await surface('grass_ground'),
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
    const textures = useLibrary(detailed, 12, scans)
    const environments = useLibrary(hdr, 2, skies)
    const trees = useLibrary(needTrees, species.length, grove)
    return {
        scans: textures ?? undefined,
        skies: environments ?? undefined,
        trees: trees ?? undefined,
        settled: textures !== undefined && environments !== undefined && trees !== undefined,
    }
}
