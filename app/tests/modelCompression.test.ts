import { expect, test } from 'bun:test'
import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { MeshoptDecoder } from 'three/addons/libs/meshopt_decoder.module.js'
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js'
import { InstancedMesh, Matrix4 } from 'three'

// Single-buffer fixture from the same subset of glTF used by the generators.
// Time keys are scalar attributes. A triangle codec may rotate indices, so
// accidentally treating time as indices changes the animation.
function example() {
    const views: object[] = []
    const accessors: object[] = []
    const parts: Buffer[] = []
    let cursor = 0
    function add(data: ArrayBufferView, type: string, count: number, extra = {}) {
        const bufferView = views.length
        views.push({
            buffer: 0,
            byteOffset: cursor,
            byteLength: data.byteLength,
            ...(data instanceof Int8Array ? { byteStride: 4 } : {}),
        })
        const padding = (4 - (data.byteLength % 4)) % 4
        parts.push(Buffer.from(data.buffer as ArrayBuffer), Buffer.alloc(padding))
        cursor += data.byteLength + padding
        accessors.push({
            bufferView,
            type,
            count,
            componentType:
                data instanceof Uint16Array ? 5123 : data instanceof Int8Array ? 5120 : 5126,
            ...extra,
        })
        return bufferView
    }
    const indices = add(new Uint16Array([0, 1, 2]), 'SCALAR', 3)
    const POSITION = add(new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0]), 'VEC3', 3, {
        min: [0, 0, 0],
        max: [1, 1, 0],
    })
    const NORMAL = add(new Int8Array([0, 0, 127, 0, 0, 0, 127, 0, 0, 0, 127, 0]), 'VEC3', 3, {
        normalized: true,
    })
    const TRANSLATION = add(new Float32Array([6, 0, 0, 9, 0, 0]), 'VEC3', 2)
    const input = add(new Float32Array([0, 11.5]), 'SCALAR', 2, { min: [0], max: [11.5] })
    const output = add(new Float32Array([0, 0, 0, 2.000012, 0, 0]), 'VEC3', 2)
    const extensions = ['KHR_mesh_quantization', 'EXT_mesh_gpu_instancing']
    const json = Buffer.from(
        JSON.stringify({
            asset: { version: '2.0' },
            scene: 0,
            scenes: [{ nodes: [0, 1], extras: { movaraStaticInstances: true } }],
            extensionsUsed: extensions,
            extensionsRequired: extensions,
            nodes: [
                {
                    mesh: 0,
                    extensions: { EXT_mesh_gpu_instancing: { attributes: { TRANSLATION } } },
                },
                { name: 'animated', mesh: 0 },
            ],
            animations: [
                {
                    channels: [{ sampler: 0, target: { node: 1, path: 'translation' } }],
                    samplers: [{ input, output }],
                },
            ],
            meshes: [{ primitives: [{ indices, attributes: { POSITION, NORMAL } }] }],
            accessors,
            bufferViews: views,
            buffers: [{ byteLength: cursor }],
        }),
    )
    const pad = Buffer.alloc((4 - (json.length % 4)) % 4, 32)
    const header = new Uint32Array([
        0x46546c67,
        2,
        28 + json.length + pad.length + cursor,
        json.length + pad.length,
        0x4e4f534a,
    ])
    return Buffer.concat([
        Buffer.from(header.buffer),
        json,
        pad,
        Buffer.from(new Uint32Array([cursor, 0x004e4942]).buffer),
        ...parts,
    ])
}

test('packed scenery keeps instance positions, normals and animation tracks', async () => {
    const dir = await mkdtemp(join(tmpdir(), 'models-'))
    try {
        const file = join(dir, 'model.glb')
        await Bun.write(file, example())
        const command = [
            process.execPath,
            join(import.meta.dir, '../../scripts/compress_models.mjs'),
            '--round-mesh',
            file,
        ]
        const pack = () => Bun.spawnSync(command, { stdout: 'pipe', stderr: 'pipe' })
        expect(pack().exitCode).toBe(0)
        const bytes = await Bun.file(file).arrayBuffer()
        const loader = new GLTFLoader().setMeshoptDecoder(MeshoptDecoder)
        const { scene, animations } = await loader.parseAsync(bytes, '')
        const mesh = scene.children[0] as InstancedMesh
        expect(scene.userData.movaraStaticInstances).toBeTrue()
        expect(mesh.count).toBe(2)
        const at = new Matrix4()
        mesh.getMatrixAt(1, at)
        expect(at.elements[12]).toBe(9)
        expect(mesh.geometry.getAttribute('normal').getZ(1)).toBe(1)
        expect(animations[0].duration).toBe(11.5)
        expect(animations[0].tracks[0].values[3]).toBe(Math.fround(2.000012))
        expect(pack().exitCode).not.toBe(0)
        expect(new Uint8Array(await Bun.file(file).arrayBuffer())).toEqual(new Uint8Array(bytes))
    } finally {
        await rm(dir, { recursive: true, force: true })
    }
})
