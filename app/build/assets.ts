import { bakeFleet } from './vehicleLod'
import { compactScene } from './sceneEdition'
import { fleetFile, squareFiles } from '../src/lib/streetFiles'
import { readFileSync, readdirSync, statSync } from 'node:fs'
import type { Plugin } from 'vite'
import { bakeTrees } from './trees'

// Bake immutable prototypes once. Publish decoded sizes so the browser can
// report a total even when the CDN compresses files or omits Content-Length.
export async function streetAssets(): Promise<Plugin> {
    const sizes: Record<string, number> = {}
    const base = new URL('../public/assets/', import.meta.url)
    for (const file of readdirSync(base, { recursive: true, encoding: 'utf8' })) {
        const stat = statSync(new URL(file, base))
        if (stat.isFile()) sizes['assets/' + file.replaceAll('\\', '/')] = stat.size
    }
    const baked = new Map<string, Uint8Array>()
    for (const [i, bytes] of (await bakeTrees()).entries()) {
        const path = 'assets/trees/' + i + '.glb'
        baked.set(path, bytes)
        sizes[path] = bytes.byteLength
    }
    const vehicles = await bakeFleet()
    baked.set(fleetFile, vehicles)
    sizes[fleetFile] = vehicles.byteLength
    const square = squareFiles.full
    const model = new URL('../../assets/scenes/XinjiekouSquare.glb', import.meta.url)
    return {
        name: 'movara-street-assets',
        async config(_, { mode }) {
            if (mode === 'demo') {
                const original = readFileSync(model)
                const compact = await compactScene(original)
                baked.set(square, original)
                baked.set(squareFiles.compact, compact)
                sizes[square] = original.length
                sizes[squareFiles.compact] = compact.length
            }
            return { define: { __STREET_SIZES__: JSON.stringify(sizes) } }
        },
        configureServer(server) {
            server.middlewares.use((req, res, next) => {
                const data = baked.get(req.url?.slice(1) ?? '')
                if (!data) return next()
                res.setHeader('Content-Type', 'model/gltf-binary')
                res.end(data)
            })
        },
        generateBundle() {
            for (const [fileName, path] of [
                ['assets/trees/LICENSE.txt', '../node_modules/@dgreenheck/ez-tree/LICENSE'],
                ['assets/fonts/OFL.txt', '../src/fonts/OFL.txt'],
            ])
                this.emitFile({
                    type: 'asset',
                    fileName,
                    source: readFileSync(new URL(path, import.meta.url)),
                })
            for (const [fileName, source] of baked) this.emitFile({ type: 'asset', fileName, source })
        },
    }
}
