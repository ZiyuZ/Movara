import { readFile } from 'node:fs/promises'
import { Document, NodeIO, type Texture } from '@gltf-transform/core'
import { ALL_EXTENSIONS, EXTMeshoptCompression, type Transform } from '@gltf-transform/extensions'
import { MeshoptDecoder, MeshoptEncoder, MeshoptSimplifier } from 'meshoptimizer'
import sharp from 'sharp'
import { Box3, Matrix4, Vector3, Color } from 'three'
import { carlaCars, urbanModels, detailedCars, workshopCars } from '../src/lib/streetFiles'

// The same authored GLB supplies the rolling rig and its distant rigid pose.
// Bake in world transforms, split paint from trim, discard textures and joints.
export async function bakeFleet() {
    await Promise.all([MeshoptDecoder.ready, MeshoptEncoder.ready, MeshoptSimplifier.ready])
    const io = new NodeIO()
        .registerExtensions(ALL_EXTENSIONS)
        .registerDependencies({ 'meshopt.decoder': MeshoptDecoder, 'meshopt.encoder': MeshoptEncoder })
    const doc = new Document()
    const buffer = doc.createBuffer()
    const scene = doc.createScene()
    for (const path of [
        ...detailedCars.keys(),
        ...workshopCars.keys(),
        ...Object.values(urbanModels),
        ...carlaCars,
    ]) {
        // The library key stays stable when the near-field authoring mesh changes.
        const master = workshopCars.get(path) ?? detailedCars.get(path) ?? path
        const source = await io.readBinary(
            await readFile(new URL('../public/' + master, import.meta.url)),
        )
        const root = source.getRoot().listScenes()[0]
        const spec = root.getExtras().movaraVehicle as
            { length: number; height: number; width: number } | undefined
        const bounds = new Box3()
        const images = new Map<Texture, { data: Buffer; width: number; height: number }>()
        for (const tex of source.getRoot().listTextures()) {
            if (
                !tex.getImage() ||
                !source
                    .getRoot()
                    .listMaterials()
                    .some((m) => m.getBaseColorTexture() === tex)
            )
                continue
            const { data, info } = await sharp(tex.getImage()!)
                .toColourspace('srgb')
                .ensureAlpha()
                .raw()
                .toBuffer({ resolveWithObject: true })
            images.set(tex, { data, width: info.width, height: info.height })
        }
        let factory: number[] | undefined
        const pieces: {
            paint: boolean
            positions: Float32Array
            indices: Uint32Array
            shade: number[]
            tint?: Float32Array
        }[] = []
        const point = new Vector3()
        root.traverse((node) => {
            const matrix = new Matrix4().fromArray(node.getWorldMatrix())
            for (const primitive of node.getMesh()?.listPrimitives() ?? []) {
                const attribute = primitive.getAttribute('POSITION')!
                const positions = new Float32Array(attribute.getCount() * 3)
                const xyz = [0, 0, 0]
                for (let i = 0; i < attribute.getCount(); i++) {
                    point
                        .fromArray(attribute.getElement(i, xyz))
                        .applyMatrix4(matrix)
                        .toArray(positions, i * 3)
                    bounds.expandByPoint(point)
                }
                const name = primitive.getMaterial()?.getName() ?? ''
                const paint = name === 'paint' || name.startsWith('MI_CarPaint')
                const shade = paint
                    ? [1, 1, 1]
                    : /glass/i.test(name)
                      ? [0.036, 0.058, 0.078]
                      : /rear|redlens/i.test(name)
                        ? [0.33, 0.008, 0.01]
                        : /metal|rim|optic|lens|drl/i.test(name)
                          ? [0.35, 0.39, 0.42]
                          : (primitive.getMaterial()?.getBaseColorFactor().slice(0, 3) ?? [
                                0.022, 0.025, 0.03,
                            ])
                const texture = primitive.getMaterial()?.getBaseColorTexture()
                const info = primitive.getMaterial()?.getBaseColorTextureInfo()
                const transform = info?.getExtension<Transform>('KHR_texture_transform')
                const uv = primitive.getAttribute(
                    'TEXCOORD_' + (transform?.getTexCoord() ?? info?.getTexCoord() ?? 0),
                )
                const [sx, sy] = transform?.getScale() ?? [1, 1]
                const [dx, dy] = transform?.getOffset() ?? [0, 0]
                let tint: Float32Array | undefined
                const img = texture && images.get(texture)
                if (uv && img && name !== 'paint' && !/glass/i.test(name)) {
                    const average = new Color(0)
                    tint = new Float32Array(positions.length)
                    const color = new Color()
                    for (let i = 0; i < uv.getCount(); i++) {
                        const [x, y] = uv.getElement(i, xyz)
                        const u = x * sx + dx,
                            v = y * sy + dy
                        const j =
                            (Math.floor((v - Math.floor(v)) * img.height) * img.width +
                                Math.floor((u - Math.floor(u)) * img.width)) *
                            4
                        color.setHex(img.data.readUInt32BE(j) >>> 8).toArray(tint, i * 3)
                        if (paint) average.add(color)
                    }
                    if (paint) {
                        factory = average.multiplyScalar(1 / uv.getCount()).toArray()
                        tint = undefined
                    }
                }
                pieces.push({
                    tint,
                    paint,
                    positions,
                    indices: new Uint32Array(primitive.getIndices()!.getArray()!),
                    shade,
                })
            }
        })
        const size = spec
            ? new Vector3(spec.length, spec.height, spec.width)
            : bounds.getSize(new Vector3())
        const origin = spec ? new Vector3() : bounds.getCenter(new Vector3())
        if (!spec) origin.y = bounds.min.y
        for (const paint of [true, false]) {
            const positions: number[] = [],
                colors: number[] = [],
                indices: number[] = []
            for (const p of pieces) {
                if (p.paint !== paint) continue
                // Welding across a palette seam bleeds rubber into the body paint.
                // Keep trim colours as an explicit error term during decimation.
                const target = Math.min(
                    p.indices.length,
                    3 * Math.max(12, Math.floor(p.indices.length / 90)),
                )
                const [lod] = p.tint
                    ? MeshoptSimplifier.simplifyWithAttributes(
                          p.indices,
                          p.positions,
                          3,
                          p.tint,
                          3,
                          [0.065, 0.08, 0.05],
                          null,
                          target,
                          0.042,
                          ['Permissive', 'Prune'],
                      )
                    : MeshoptSimplifier.simplify(p.indices, p.positions, 3, target, 0.042, [
                          'Permissive',
                          'Prune',
                      ])
                const ids = new Map<number, number>()
                for (const i of lod) {
                    if (!ids.has(i)) {
                        ids.set(i, positions.length / 3)
                        const { x, y, z } = point
                            .fromArray(p.positions, i * 3)
                            .sub(origin)
                            .divide(size)
                        positions.push(x, y, z)
                        if (p.tint) colors.push(p.tint[i * 3], p.tint[i * 3 + 1], p.tint[i * 3 + 2])
                        else colors.push(...p.shade)
                    }
                    indices.push(ids.get(i)!)
                }
            }
            if (!indices.length) continue
            if (positions.length / 3 > 65535) throw Error(path)
            const primitive = doc.createPrimitive()
            for (const [semantic, values] of [
                ['POSITION', positions],
                ['COLOR_0', colors],
            ] as const)
                primitive.setAttribute(
                    semantic,
                    doc
                        .createAccessor()
                        .setBuffer(buffer)
                        .setType('VEC3')
                        .setArray(new Float32Array(values)),
                )
            primitive.setIndices(
                doc
                    .createAccessor()
                    .setBuffer(buffer)
                    .setType('SCALAR')
                    .setArray(new Uint16Array(indices)),
            )
            scene.addChild(
                doc
                    .createNode()
                    .setExtras({ path, paint, factory: paint ? factory : undefined })
                    .setMesh(doc.createMesh().addPrimitive(primitive)),
            )
        }
    }
    doc.createExtension(EXTMeshoptCompression).setRequired(true)
    return io.writeBinary(doc)
}
