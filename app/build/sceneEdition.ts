import { NodeIO } from '@gltf-transform/core'
import { ALL_EXTENSIONS, EXTMeshoptCompression } from '@gltf-transform/extensions'
import { prune } from '@gltf-transform/functions'
import { MeshoptDecoder, MeshoptEncoder } from 'meshoptimizer'
import sharp from 'sharp'

// Strip the close-up layer offline. Empty nodes locate trees, lights and buildings.
export async function compactScene(source: Uint8Array) {
    await Promise.all([MeshoptDecoder.ready, MeshoptEncoder.ready])
    const io = new NodeIO().registerExtensions(ALL_EXTENSIONS)
        .registerDependencies({ 'meshopt.decoder': MeshoptDecoder, 'meshopt.encoder': MeshoptEncoder })
    const doc = await io.readBinary(source)
    const root = doc.getRoot()
    function remove(node: import('@gltf-transform/core').Node) {
        for (const child of node.listChildren()) remove(child)
        node.dispose()
    }
    for (const node of root.listNodes()) {
        const { movaraDetail, movaraLod } = node.getExtras()
        if (movaraDetail || (movaraLod && typeof movaraLod === 'object' &&
            'level' in movaraLod && movaraLod.level === 'fine')) remove(node)
    }
    await doc.transform(prune({ keepLeaves: true, keepAttributes: true }))
    for (const texture of root.listTextures()) {
        const bytes = texture.getImage()
        if (!bytes || texture.getMimeType() !== 'image/webp') continue
        const reduced = await sharp(bytes)
            .resize(768, 768, { fit: 'inside', withoutEnlargement: true })
            .webp({ quality: 82 }).toBuffer()
        if (reduced.length < bytes.length) texture.setImage(reduced)
    }
    doc.createExtension(EXTMeshoptCompression).setRequired(true)
    return io.writeBinary(doc)
}
