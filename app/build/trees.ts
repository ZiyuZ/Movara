import {
    Box3,
    MeshPhongMaterial,
    TextureLoader,
    Texture,
    Vector3,
    type BufferGeometry,
} from 'three'
import { planeBark, sprayMap } from './avenue'
import { EXTMeshoptCompression } from '@gltf-transform/extensions'
import { MeshoptEncoder, MeshoptSimplifier } from 'meshoptimizer'
import { Document, NodeIO } from '@gltf-transform/core'
import { species } from '../src/lib/streetFiles'

// ez-tree normally loads every preset via HTMLImageElement when imported.
// Capture the embedded image URLs in the build process, keeping only the maps we use.
export async function bakeTrees() {
    const load = TextureLoader.prototype.load
    TextureLoader.prototype.load = (url) => {
        const map = new Texture<HTMLImageElement>()
        map.userData.src = url
        return map
    }
    try {
        await Promise.all([MeshoptSimplifier.ready, MeshoptEncoder.ready])
        const library = await import('@dgreenheck/ez-tree')
        return await Promise.all(species.map((name) => growTree(library, name)))
    } finally {
        TextureLoader.prototype.load = load
    }
}

async function growTree(
    { Tree, TreePreset }: typeof import('@dgreenheck/ez-tree'),
    name: (typeof species)[number],
) {
    const tree = new Tree()
    const plane = name === 'London Plane'
    const avenue = plane || name === 'Camphor'
    Object.assign(tree.options, structuredClone(TreePreset[avenue ? 'Oak Medium' : name]))
    const { branch, leaves } = tree.options
    branch.start[1] = Math.max(0.365, branch.start[1])
    if (name === 'Aspen Medium') branch.radius[0] *= 1.52
    Object.assign(branch.children, branch.levels === 2 ? { 0: 15, 1: 9 } : { 0: 9, 1: 5, 2: 3 })
    Object.assign(branch.sections, { 0: 12, 1: 7, 2: 5, 3: 3 })
    Object.assign(branch.segments, { 0: 10, 1: 7, 2: 5, 3: 3 })
    // More, smaller sprays. Avoid huge flat leaf cards at pedestrian height.
    leaves.count = 18
    leaves.size *= 1.72
    leaves.sizeVariance = 0.38
    if (avenue) {
        tree.options.seed = plane ? 7265 : 1837
        branch.start[1] = plane ? 0.34 : 0.38
        branch.radius[0] = plane ? 1.68 : 1.49
        Object.assign(branch.children, { 0: plane ? 7 : 10, 1: 5, 2: 3 })
        Object.assign(branch.length, plane
            ? { 0: 29, 1: 17, 2: 11, 3: 6 }
            : { 0: 31, 1: 14, 2: 10, 3: 5 })
        Object.assign(branch.angle, plane ? { 1: 49, 2: 50 } : { 1: 66, 2: 47 })
        leaves.size = plane ? 5.8 : 5.1
        leaves.count = plane ? 14 : 11
        leaves.sizeVariance = 0.26
    }
    tree.generate()
    const box = new Box3().setFromObject(tree, true)
    const h = box.max.y - box.min.y
    let spread = 0
    for (const mesh of [tree.branchesMesh, tree.leavesMesh]) {
        const pos = mesh.geometry.getAttribute('position')
        for (let i = 0; i < pos.count; i++)
            spread = Math.max(spread, Math.hypot(pos.getX(i), pos.getZ(i)))
    }
    // Normalize height and bound the canopy even after an arbitrary yaw.
    const radius = 1 / spread
    const crown = tree.leavesMesh.geometry
    crown.computeBoundingBox()
    const pivot = (crown.boundingBox!.min.y - box.min.y) / h
    function extract({ geometry, material }: typeof tree.leavesMesh) {
        if (!(material instanceof MeshPhongMaterial) || !material.map)
            throw new Error('Missing tree texture')
        geometry.translate(0, -box.min.y, 0)
        geometry.scale(radius, 1 / h, radius)
        // Keep the first leaf above the clear trunk while preserving branch joins.
        const clear = 0.32
        if (pivot > 0 && pivot < clear) {
            const points = geometry.getAttribute('position')
            for (let i = 0; i < points.count; i++) {
                const y = points.getY(i)
                points.setY(
                    i,
                    y <= pivot
                        ? (y * clear) / pivot
                        : clear + ((y - pivot) * (1 - clear)) / (1 - pivot),
                )
            }
            geometry.computeVertexNormals()
            geometry.computeBoundingBox()
            geometry.computeBoundingSphere()
        }
        if (geometry === crown) {
            // Blend card normals toward the crown envelope. A crossed pair
            // of leaf cards should read as one spray, not two dark planes.
            const n = geometry.getAttribute('normal'),
                p = geometry.getAttribute('position')
            const outward = new Vector3(),
                normal = new Vector3()
            for (let i = 0; i < p.count; i++) {
                outward.set(p.getX(i), (p.getY(i) - 0.56) * 4.2, p.getZ(i)).normalize()
                normal.fromBufferAttribute(n, i)
                if (normal.dot(outward) < 0) normal.negate()
                normal.lerp(outward, 0.65).normalize()
                n.setXYZ(i, normal.x, normal.y, normal.z)
            }
        }
        material.map.anisotropy = 4
        material.dispose()
        return { geometry, map: material.map }
    }
    const wood = extract(tree.branchesMesh),
        leaf = extract(tree.leavesMesh)
    if (avenue) {
        leaf.map.userData.src = 'data:image/png;base64,' + (await sprayMap(plane)).toString('base64')
        if (plane) {
            wood.map.userData.src = 'data:image/jpeg;base64,' + (await planeBark()).toString('base64')
            wood.map.repeat.set(1, 6)
        }
    }
    // Retain a distributed subset of the same sprays at distance. Expand
    // each card around its centre to preserve projected canopy density.
    const far = leaf.geometry.clone()
    const stride = 9
    const pos = far.getAttribute('position')
    const indices: number[] = []
    const mid = new Vector3(),
        point = new Vector3()
    for (let i = 0; i + 3 < pos.count; i += 4 * stride) {
        mid.fromBufferAttribute(pos, i).lerp(point.fromBufferAttribute(pos, i + 2), 0.5)
        for (let j = i; j < i + 4; j++) {
            point.fromBufferAttribute(pos, j).lerp(mid, -1.45)
            // Keep distant foliage inside the same clearance envelope as the full tree.
            const extent = Math.max(1, Math.hypot(point.x, point.z))
            pos.setXYZ(j, point.x / extent, Math.max(0.32, Math.min(1, point.y)), point.z / extent)
        }
        const first = i / stride
        indices.push(first, first + 1, first + 2, first, first + 2, first + 3)
    }
    for (const attr of Object.values(far.attributes)) {
        const { array, itemSize } = attr
        const block = 4 * itemSize
        for (let i = 0; i < array.length; i += block * stride)
            array.copyWithin(i / stride, i, i + block)
    }
    far.setIndex(indices)
    // The distant trunk reuses the original vertex streams and bark texture.
    // Only bake an alternative index buffer. No simplifier runs in the browser.
    const [trunk] = MeshoptSimplifier.simplify(
        new Uint32Array(wood.geometry.index!.array),
        new Float32Array(wood.geometry.getAttribute('position').array),
        3,
        360 * 3,
        0.018,
        ['Permissive', 'Prune'],
    )
    const doc = new Document()
    const scene = doc.createScene()
    const buffer = doc.createBuffer()
    function add(part: string, geometry: BufferGeometry, map?: Texture) {
        const primitive = doc.createPrimitive()
        for (const [attribute, semantic] of [
            ['position', 'POSITION'],
            ['normal', 'NORMAL'],
            ['uv', 'TEXCOORD_0'],
        ]) {
            const a = geometry.getAttribute(attribute)
            const values = new Float32Array(
                geometry === far
                    ? a.array.subarray(0, (indices.length / 6) * 4 * a.itemSize)
                    : a.array,
            )
            if (attribute === 'uv') {
                for (let i = 0; i < values.length; i += 2) {
                    values[i] *= map?.repeat.x ?? 1
                    values[i + 1] = 1 - values[i + 1] * (map?.repeat.y ?? 1)
                }
            }
            primitive.setAttribute(
                semantic,
                doc
                    .createAccessor()
                    .setBuffer(buffer)
                    .setType(a.itemSize === 2 ? 'VEC2' : 'VEC3')
                    .setArray(values),
            )
        }
        primitive.setIndices(
            doc.createAccessor().setBuffer(buffer).setArray(new Uint16Array(geometry.index!.array)),
        )
        if (map) {
            const [header, data] = map.userData.src.split(',')
            const image = doc
                .createTexture()
                .setImage(Buffer.from(data, 'base64'))
                .setMimeType(header.slice(5, -7))
            primitive.setMaterial(doc.createMaterial().setBaseColorTexture(image))
        }
        scene.addChild(doc.createNode(part).setMesh(doc.createMesh().addPrimitive(primitive)))
        return primitive
    }
    const branches = add('wood', wood.geometry, wood.map)
    const proxy = branches
        .clone()
        .setIndices(doc.createAccessor().setBuffer(buffer).setArray(new Uint16Array(trunk)))
    scene.addChild(doc.createNode('trunk').setMesh(doc.createMesh().addPrimitive(proxy)))
    add('leaf', leaf.geometry, leaf.map)
    add('far', far)
    doc.createExtension(EXTMeshoptCompression).setRequired(true)
    return new NodeIO().registerExtensions([EXTMeshoptCompression])
        .registerDependencies({ 'meshopt.encoder': MeshoptEncoder }).writeBinary(doc)
}
