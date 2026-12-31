// Pack generated GLBs with one dense accessor per view. Retain images,
// instance transforms, animations and project extras. Only mesh attributes
// explicitly generated with --round-mesh lose low floating-point bits.
import { readFile, rename, rm, writeFile } from 'node:fs/promises'
import { randomUUID } from 'node:crypto'
import { MeshoptEncoder as encoder } from '../app/node_modules/meshoptimizer/meshopt_encoder.js'

const ext = 'EXT_meshopt_compression'
// These extensions do not change the mesh buffer layout.
const supported = new Set([
    'EXT_mesh_gpu_instancing',
    'KHR_mesh_quantization',
    'KHR_materials_emissive_strength',
    'EXT_texture_webp',
])
const align = (n) => (n + 3) & ~3
await encoder.ready
const paths = process.argv.slice(2)
const roundMesh = paths[0] === '--round-mesh'
if (roundMesh) paths.shift()
if (!paths.length) throw Error('Usage: bun scripts/compress_models.mjs [--round-mesh] file.glb ...')
for (const path of paths) {
    const glb = await readFile(path)
    const jsonEnd = 20 + glb.readUInt32LE(12)
    const doc = JSON.parse(glb.subarray(20, jsonEnd).toString())
    if (
        glb.toString('ascii', 0, 4) !== 'glTF' ||
        glb.readUInt32LE(4) !== 2 ||
        glb.readUInt32LE(8) !== glb.length ||
        glb.readUInt32LE(jsonEnd + 4) !== 0x004e4942 ||
        doc.buffers.length !== 1 ||
        doc.buffers[0].uri ||
        doc.extensionsUsed?.some((x) => !supported.has(x))
    )
        throw Error('Expected a single-buffer generated GLB')
    const bin = glb.subarray(jsonEnd + 8)
    doc.extensionsUsed = [...(doc.extensionsUsed ?? []), ext]
    doc.extensionsRequired = [...(doc.extensionsRequired ?? []), ext]
    const data = []
    let cursor = 0
    const byView = new Map(doc.accessors.map((a) => [a.bufferView, a]))
    if (
        byView.size !== doc.accessors.length ||
        doc.accessors.some(
            (a) => !doc.bufferViews[a.bufferView] || !a.count || a.sparse || a.byteOffset,
        )
    )
        throw Error('Expected a single dense accessor per view')
    const geometry = new Set()
    const triangles = new Set()
    for (const mesh of doc.meshes) {
        for (const primitive of mesh.primitives) {
            if (primitive.indices == null || (primitive.mode ?? 4) !== 4)
                throw Error('Expected indexed triangles')
            triangles.add(doc.accessors[primitive.indices])
            for (const a of Object.values(primitive.attributes)) geometry.add(doc.accessors[a])
        }
    }
    for (const [i, view] of doc.bufferViews.entries()) {
        const offset = view.byteOffset ?? 0
        const source = bin.subarray(offset, offset + view.byteLength)
        if (view.buffer !== 0 || source.length !== view.byteLength) throw Error('Invalid GLB view')
        const a = byView.get(i)
        let encoded = source
        if (a) {
            const stride = source.byteLength / a.count
            // Animation time is SCALAR too. It must never be reordered as triangles.
            const mode = triangles.has(a) ? 'TRIANGLES' : 'ATTRIBUTES'
            if (
                mode === 'TRIANGLES'
                    ? a.count % 3 || ![2, 4].includes(stride)
                    : stride % 4 || stride < 4 || stride > 256
            )
                throw Error('Unsupported GLB stride')
            // Round close-up coordinates to 0.061 mm. This leaves the
            // accessor in metres, without a second skin transform, and
            // removes noisy low bits before the delta compressor.
            if (
                roundMesh &&
                geometry.has(a) &&
                a.type === 'VEC3' &&
                a.componentType === 5126 &&
                stride === 12
            ) {
                const round = (v) => Math.round(v * 16384) / 16384
                const values = new Float32Array(source.buffer, source.byteOffset, a.count * 3)
                for (let j = 0; j < values.length; j++) values[j] = round(values[j])
                if (a.min) a.min = a.min.map(round)
                if (a.max) a.max = a.max.map(round)
            }
            encoded = encoder.encodeGltfBuffer(source, a.count, stride, mode, 0)
            view.buffer = 1
            view.extensions = {
                [ext]: {
                    buffer: 0,
                    byteOffset: cursor,
                    byteLength: encoded.byteLength,
                    byteStride: stride,
                    count: a.count,
                    mode,
                },
            }
        } else {
            view.byteOffset = cursor
        }
        data.push(encoded)
        const size = align(encoded.byteLength)
        if (size > encoded.byteLength) data.push(Buffer.alloc(size - encoded.byteLength))
        cursor += size
    }
    doc.buffers = [
        { byteLength: cursor },
        { byteLength: bin.byteLength, extensions: { [ext]: { fallback: true } } },
    ]
    const json = Buffer.from(JSON.stringify(doc))
    const length = 28 + align(json.byteLength) + cursor
    const header = Buffer.alloc(20)
    const chunk = Buffer.alloc(8)
    header.write('glTF')
    header.writeUInt32LE(2, 4)
    header.writeUInt32LE(length, 8)
    header.writeUInt32LE(align(json.byteLength), 12)
    header.write('JSON', 16)
    chunk.writeUInt32LE(cursor, 0)
    chunk.write('BIN', 4)
    const pad = Buffer.alloc(align(json.byteLength) - json.byteLength, 32)
    const temporary = path + '.' + randomUUID() + '.tmp'
    try {
        await writeFile(temporary, Buffer.concat([header, json, pad, chunk, ...data]), {
            flag: 'wx',
        })
        await rename(temporary, path)
    } finally {
        await rm(temporary, { force: true })
    }
    console.log(path.split('/').at(-1), Math.round(length / 1024), 'KiB compressed')
}
