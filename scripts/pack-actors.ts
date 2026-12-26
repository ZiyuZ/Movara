// Use the renderer's catalog. No private GLBs or tooling enter the web bundle.
import { catalog } from '../app/src/lib/actorCatalog'
import { mkdir, mkdtemp, rename, rm } from 'node:fs/promises'
import { dirname } from 'node:path'

const root = '.local/optimized-assets'
const filter = new Set(Bun.argv.slice(2))
const tool = ['bunx', '--bun', '@gltf-transform/cli@4.2.1']
async function transform(...args: string[]) {
    const child = Bun.spawn([...tool, ...args], { stdout: 'inherit', stderr: 'inherit' })
    if ((await child.exited) !== 0) throw Error(`glTF Transform failed for ${args[1]}`)
}
await mkdir(root, { recursive: true })
const temp = await mkdtemp(root + '/.pack-')
let count = 0
try {
    for (const [kind, names] of Object.entries(catalog)) {
        for (const name of names) {
            if (filter.size && !filter.has(name)) continue
            const dir = kind === 'animations' ? 'animations/gen2' : kind
            const path = `carla/${dir}/${name}.glb`
            const input = '.local/assets/' + path
            const output = root + '/' + path
            if (!(await Bun.file(input).exists())) continue
            const packed = temp + '/mesh.glb'
            const compressed = temp + '/textures.glb'
            // Keep the exact node hierarchy, skin bindings and material names used by fixtures.
            await transform(
                'dedup',
                input,
                packed,
                '--materials',
                'false',
                '--skins',
                'false',
                '--meshes',
                'false',
            )
            const choices = [input, packed]
            if (kind !== 'animations') {
                await transform(
                    'webp',
                    packed,
                    compressed,
                    '--formats',
                    'png',
                    '--lossless',
                    'true',
                )
                choices.push(compressed)
            }
            const best = choices.reduce((a, b) => (Bun.file(a).size <= Bun.file(b).size ? a : b))
            await mkdir(dirname(output), { recursive: true })
            await Bun.write(temp + '/ready.glb', Bun.file(best))
            await rename(temp + '/ready.glb', output)
            console.log(`${path}   ${Bun.file(input).size} → ${Bun.file(output).size} bytes`)
            count++
        }
    }
    if (!count) throw Error('No matching GLB files under .local/assets/carla/')
} finally {
    await rm(temp, { recursive: true, force: true })
}
