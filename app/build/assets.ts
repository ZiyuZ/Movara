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
    const trees = new Map<string, Uint8Array>()
    for (const [i, bytes] of (await bakeTrees()).entries()) {
        const path = 'assets/trees/' + i + '.glb'
        trees.set(path, bytes)
        sizes[path] = bytes.byteLength
    }
    const square = 'assets/scenes/XinjiekouSquare.glb'
    const model = new URL('../../' + square, import.meta.url)
    return {
        name: 'movara-street-assets',
        config(_, { mode }) {
            if (mode === 'demo') sizes[square] = statSync(model).size
            return { define: { __STREET_SIZES__: JSON.stringify(sizes) } }
        },
        configureServer(server) {
            server.middlewares.use((req, res, next) => {
                const data = trees.get(req.url?.slice(1) ?? '')
                if (!data) return next()
                res.setHeader('Content-Type', 'model/gltf-binary')
                res.end(data)
            })
        },
        generateBundle() {
            if (sizes[square])
                this.emitFile({ type: 'asset', fileName: square, source: readFileSync(model) })
            for (const [fileName, path] of [
                ['assets/trees/LICENSE.txt', '../node_modules/@dgreenheck/ez-tree/LICENSE'],
                ['assets/fonts/OFL.txt', '../src/fonts/OFL.txt'],
            ])
                this.emitFile({
                    type: 'asset',
                    fileName,
                    source: readFileSync(new URL(path, import.meta.url)),
                })
            for (const [fileName, source] of trees)
                this.emitFile({ type: 'asset', fileName, source })
        },
    }
}
