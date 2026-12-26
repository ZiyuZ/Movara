import {
    Box3,
    MeshPhongMaterial,
    BufferGeometry,
    CanvasTexture,
    Float32BufferAttribute,
    SRGBColorSpace,
    Vector3,
} from 'three'
import { canvas, sequence } from './textures'

// A transparent spray of twigs and leaves. Keep gaps through the crown so its
// silhouette and cast shadow resolve into individual sprays at street level.
export function foliage() {
    const ctx = canvas(512),
        random = sequence(72)
    ctx.lineCap = 'round'
    function branch(x: number, y: number, a: number, length: number, depth: number) {
        const dx = Math.cos(a) * length,
            dy = Math.sin(a) * length
        ctx.strokeStyle = depth === 0 ? '#716848' : '#695c42'
        ctx.lineWidth = 1.2 + depth * 1.4
        ctx.beginPath()
        ctx.moveTo(x, y)
        ctx.lineTo(x + dx, y + dy)
        ctx.stroke()
        if (depth) {
            for (let i = 0; i < 5; i++) {
                const t = 0.37 + i * 0.15
                const angle =
                    a +
                    (i === 4 ? random() * 0.32 - 0.16 : (i % 2 ? 1 : -1) * (0.46 + random() * 0.6))
                branch(x + dx * t, y + dy * t, angle, length * (0.47 + random() * 0.3), depth - 1)
            }
            return
        }
        for (let j = 0; j < 6; j++) {
            const t = 0.22 + random() * 0.84
            const l = 9 + random() * 14
            const value = Math.floor(149 + random() * 104)
            ctx.fillStyle = 'rgb(' + value + ',' + value + ',' + Math.round(value * 0.86) + ')'
            ctx.beginPath()
            ctx.ellipse(
                x + dx * t + (random() - 0.5) * 29,
                y + dy * t + (random() - 0.5) * 30,
                l,
                l * (0.32 + random() * 0.3),
                a + (random() - 0.5) * 2.6,
                0,
                Math.PI * 2,
            )
            ctx.fill()
        }
    }
    for (let i = 0; i < 7; i++) branch(256, 262, i * 2.4, 90 + random() * 32, 2)
    const map = new CanvasTexture(ctx.canvas)
    map.colorSpace = SRGBColorSpace
    map.anisotropy = 4
    return map
}

// Tilt overlapping foliage cards in all directions, with outward shading normals.
export function crownGeometry() {
    const positions: number[] = [],
        normals: number[] = [],
        uvs: number[] = [],
        indices: number[] = [],
        colors: number[] = []
    const rand = sequence(352)
    const up = new Vector3(0, 1, 0)
    const count = 9
    for (let i = 0; i < count; i++) {
        const y = ((i + 0.5) * 2) / count - 1
        const a = i * 2.4,
            r = Math.sqrt(1 - y * y)
        const axis = new Vector3(Math.cos(a) * r, y, Math.sin(a) * r)
        const side = new Vector3()
            .crossVectors(up, axis)
            .normalize()
            .applyAxisAngle(axis, rand() * Math.PI)
        const top = new Vector3().crossVectors(axis, side)
        const origin = axis.clone().multiplyScalar(0.14 + rand() * 0.23)
        const scale = 0.31 + rand() * 0.17
        for (const [u, v] of [
            [0, 0],
            [1, 0],
            [1, 1],
            [0, 1],
        ]) {
            const p = origin
                .clone()
                .addScaledVector(side, (2 * u - 1) * scale)
                .addScaledVector(top, (2 * v - 1) * scale)
            const normal = p.clone().addScaledVector(axis, 0.12).normalize()
            positions.push(...p.toArray())
            normals.push(...normal.toArray())
            uvs.push(u, v)
            const shade = 0.96 + p.y * 0.35
            colors.push(shade, shade, shade)
        }
        const n = i * 4
        indices.push(n, n + 1, n + 2, n, n + 2, n + 3)
    }
    const g = new BufferGeometry()
    g.setAttribute('position', new Float32BufferAttribute(positions, 3))
    g.setAttribute('normal', new Float32BufferAttribute(normals, 3))
    g.setAttribute('color', new Float32BufferAttribute(colors, 3))
    g.setAttribute('uv', new Float32BufferAttribute(uvs, 2))
    g.setIndex(indices)
    return g
}

export function bark() {
    const ctx = canvas(256),
        random = sequence(43)
    ctx.fillStyle = '#dad3cc'
    ctx.fillRect(0, 0, 256, 256)
    for (let i = 0; i < 1300; i++) {
        ctx.fillStyle = random() < 0.4 ? '#ffffff52' : '#41291835'
        ctx.fillRect(random() * 256, random() * 256 - 20, 0.7 + random() * 3, 4 + random() * 34)
    }
    const map = new CanvasTexture(ctx.canvas)
    map.colorSpace = SRGBColorSpace
    return map
}

export const species = ['Ash Medium', 'Oak Medium', 'Aspen Medium'] as const
// One dominant species per road. Individual plants have their own random stream
// so changing a branch count never changes the planting plan down the street.
export type TreeSpecimen = { species: number; rnd: () => number }

export function streetTree(road: string) {
    let seed = 0
    for (const letter of road) seed = (Math.imul(seed, 31) + letter.charCodeAt(0)) >>> 0
    const dominant = seed % species.length
    return (station: number, side: number) => {
        const rnd = sequence(
            Math.imul(seed + 1, 73856093) ^ Math.imul(station + 1, 19349663) ^ side,
        )
        const offset = rnd() < 0.69 ? 0 : 1 + Math.floor(rnd() * (species.length - 1))
        return { species: (dominant + offset) % species.length, rnd }
    }
}

export async function growTree(
    { Tree, TreePreset }: typeof import('@dgreenheck/ez-tree'),
    name: (typeof species)[number],
) {
    const tree = new Tree()
    Object.assign(tree.options, structuredClone(TreePreset[name]))
    const { branch, leaves } = tree.options
    branch.start[1] = Math.max(0.45, branch.start[1])
    if (name === 'Aspen Medium') branch.radius[0] *= 1.52
    Object.assign(branch.children, branch.levels === 2 ? { 0: 13, 1: 6 } : { 0: 7, 1: 4, 2: 2 })
    Object.assign(branch.sections, { 0: 8, 1: 5, 2: 3, 3: 2 })
    Object.assign(branch.segments, { 0: 7, 1: 5, 2: 3, 3: 3 })
    // More, smaller sprays. Avoid huge flat leaf cards at pedestrian height.
    leaves.count = 12
    leaves.size *= 2.56
    leaves.sizeVariance = 0.38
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
        const clear = 0.345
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
    // Retain a distributed subset of the same sprays at distance. Expand
    // each card around its centre to preserve projected canopy density.
    const far = leaf.geometry.clone()
    const pos = far.getAttribute('position')
    const indices: number[] = []
    const mid = new Vector3(),
        point = new Vector3()
    for (let i = 0; i + 3 < pos.count; i += 12) {
        mid.fromBufferAttribute(pos, i).lerp(point.fromBufferAttribute(pos, i + 2), 0.5)
        for (let j = i; j < i + 4; j++) {
            point.fromBufferAttribute(pos, j).lerp(mid, -0.48)
            pos.setXYZ(j, point.x, point.y, point.z)
        }
        indices.push(i, i + 1, i + 2, i, i + 2, i + 3)
    }
    far.setIndex(indices)
    far.computeBoundingSphere()
    return {
        far,
        wood,
        leaf,
        dispose() {
            far.dispose()
            for (const part of [wood, leaf]) {
                part.geometry.dispose()
                part.map.dispose()
            }
        },
    }
}
