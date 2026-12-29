// Compress the indexed, single-accessor buffer views written by geometry.py.
// Keep images, node transforms, material names and Movara extras byte-compatible
// with the ordinary glTF loader. No copy of the uncompressed buffer is shipped.
import { readFile, writeFile } from 'node:fs/promises'
import { MeshoptEncoder as encoder } from '../../app/node_modules/meshoptimizer/meshopt_encoder.js'

const ext = 'EXT_meshopt_compression'
const align = (n) => (n + 3) & ~3
await encoder.ready
for (const path of process.argv.slice(2)) {
    const glb = await readFile(path)
    const jsonEnd = 20 + glb.readUInt32LE(12)
    const doc = JSON.parse(glb.subarray(20, jsonEnd).toString())
    if (doc.buffers.length !== 1 || doc.extensionsRequired)
        throw Error('Expected a raw vehicle GLB')
    const bin = glb.subarray(jsonEnd + 8)
    doc.extensionsRequired = doc.extensionsUsed = [ext]
    const data = []
    let cursor = 0
    const byView = new Map(doc.accessors.map((a) => [a.bufferView, a]))
    for (const [i, view] of doc.bufferViews.entries()) {
        const source = bin.subarray(view.byteOffset, view.byteOffset + view.byteLength)
        const a = byView.get(i)
        let encoded = source
        if (a) {
            const stride = source.byteLength / a.count
            const mode = a.type === 'SCALAR' ? 'TRIANGLES' : 'ATTRIBUTES'
            // Round close-up coordinates to 0.061 mm. This leaves the
            // accessor in metres, without a second skin transform, and
            // removes noisy low bits before the delta compressor.
            if (a.type === 'VEC3' && a.componentType === 5126) {
                const round = (v) => Math.round(v * 16384) / 16384
                const values = new Float32Array(source.buffer, source.byteOffset, a.count * 3)
                for (let j = 0; j < values.length; j++) values[j] = round(values[j])
                a.min = a.min.map(round)
                a.max = a.max.map(round)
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
    await writeFile(path, Buffer.concat([header, json, pad, chunk, ...data]))
    console.log(path.split('/').at(-1), Math.round(length / 1024), 'KiB compressed')
}
