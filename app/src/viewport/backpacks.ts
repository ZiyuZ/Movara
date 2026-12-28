import {
    BoxGeometry,
    BufferGeometry,
    CatmullRomCurve3,
    Color,
    Float32BufferAttribute,
    Mesh,
    MeshStandardMaterial,
    type Object3D,
    TubeGeometry,
    Vector3,
} from 'three'
import { RoundedBoxGeometry } from 'three/addons/geometries/RoundedBoxGeometry.js'
import type { Backpack } from '@/generated'

const colors = [0x528fa5, 0xc66539, 0x97826b, 0x6e9381, 0x6581b9, 0x97384d]
const trim = 0x252e39
const zip = 0x171c23
const metal = 0xc6c5bd
type XYZ = [number, number, number]

// Geometry is authored in metres in an upright chest frame (+Z forward).
// Bake the pieces together once, including the straps, for one draw per pack.
function packShape(type: Backpack, cloth: number, back: number, chest: number) {
    const positions: number[] = [],
        normals: number[] = [],
        colors: number[] = []
    const tint = new Color()
    function add(g: BufferGeometry, color: number) {
        const { position: p, normal: n } = g.attributes
        tint.setHex(color)
        for (let i = 0; i < (g.index?.count ?? p.count); i++) {
            const k = g.index ? g.index.getX(i) : i
            positions.push(p.getX(k), p.getY(k), p.getZ(k))
            normals.push(n.getX(k), n.getY(k), n.getZ(k))
            colors.push(tint.r, tint.g, tint.b)
        }
        g.dispose()
    }
    function panel(color: number, at: XYZ, size: XYZ, bevel = 0) {
        const part = bevel ? new RoundedBoxGeometry(...size, 1, bevel) : new BoxGeometry(...size)
        add(part.translate(...at), color)
    }
    function piping(color: number, radius: number, path: XYZ[]) {
        const line = new CatmullRomCurve3(path.map((p) => new Vector3(...p)))
        add(new TubeGeometry(line, 2 * path.length, radius, 5), color)
    }
    const large = type === 'TravelPack'
    const height = large ? 0.445 : 0.363,
        width = large ? 0.31 : 0.271
    const top = 0.153,
        mid = top - height / 2,
        floor = top - height
    const face = -back - (large ? 0.109 : 0.094)
    const depth = -face - back + 0.035
    panel(cloth, [0, mid, face + depth / 2], [width, height, depth], 0.051)
    // Small compartments are raised from the outer shell.
    const pocketH = large ? 0.26 : 0.158
    const pocketY = floor + 0.036 + pocketH / 2
    panel(large ? cloth : trim, [0, pocketY, face], [width - 0.039, pocketH, 0.052], 0.024)
    panel(trim, [0, floor + 0.032, face + depth / 2], [width + 0.003, 0.062, depth + 0.003], 0.03)
    const y = pocketY + pocketH / 2 - 0.045
    panel(zip, [0, y, face - 0.026], [width - 0.09, 0.007, 0.003])
    panel(metal, [0.063, y - 0.014, face - 0.03], [0.009, 0.031, 0.004])
    panel(trim, [0, top - 0.073, face - 0.001], [0.063, 0.034, 0.005])
    panel(0xe6c684, [0, top - 0.073, face - 0.004], [0.042, 0.011, 0.002])
    if (large) {
        // Elastic side pockets, compression webbing and luggage tag.
        for (const s of [-1, 1]) {
            panel(
                trim,
                [s * (width / 2 - 0.014), floor + 0.119, face + 0.078],
                [0.043, 0.151, 0.112],
                0.021,
            )
            panel(trim, [s * (width / 2), 0.022, face + 0.062], [0.006, 0.022, 0.109])
            panel(zip, [s * (width / 2 + 0.004), 0.022, face + 0.059], [0.012, 0.03, 0.033])
        }
        panel(0xffbe54, [-0.079, y - 0.056, face - 0.029], [0.047, 0.074, 0.005])
        panel(0xfff8df, [-0.079, y - 0.05, face - 0.032], [0.035, 0.043, 0.003])
    }
    const seam = width / 2 - 0.009
    const z = face + 0.037
    piping(zip, 0.003, [
        [-seam, floor + 0.091, z],
        [-seam, top - 0.06, z],
        [-seam + 0.032, top - 0.012, z],
        [0, top, z],
        [seam - 0.032, top - 0.012, z],
        [seam, top - 0.06, z],
        [seam, floor + 0.091, z],
    ])
    piping(trim, 0.009, [
        [-0.043, top - 0.014, z + 0.029],
        [-0.033, top + 0.025, z + 0.029],
        [0.033, top + 0.025, z + 0.029],
        [0.043, top - 0.014, z + 0.029],
    ])
    for (const s of [-1, 1]) {
        const strap = new CatmullRomCurve3([
            new Vector3(s * 0.089, 0.084, -back - 0.021),
            new Vector3(s * 0.108, 0.174, -0.076),
            new Vector3(s * 0.114, 0.213, 0.008),
            new Vector3(s * 0.116, 0.186, chest - 0.036),
            new Vector3(s * 0.118, 0.095, chest - 0.009),
            new Vector3(s * 0.122, 0.002, chest),
            new Vector3(s * 0.139, -0.093, chest - 0.003),
            new Vector3(s * 0.163, -0.147, 0.045),
            new Vector3(s * 0.157, -0.159, -0.047),
            new Vector3(s * 0.118, floor + 0.068, -back - 0.018),
        ])
        const normal = new Vector3()
        const v = new Vector3()
        for (const [r, w, color] of [
            [0.007, 0.025, trim],
            [0.008, 0.017, cloth],
        ]) {
            const g = new TubeGeometry(strap, 24, 1, 8)
            // Flatten the padded band along the shoulder. Keep the wide
            // axis transverse as it curves from back to front.
            const p = g.attributes.position
            const across = new Vector3(1, 0, 0)
            for (let i = 0; i <= 24; i++) {
                const c = strap.getPointAt(i / 24)
                const tangent = strap.getTangentAt(i / 24)
                normal.crossVectors(tangent, across).normalize()
                const side = new Vector3().crossVectors(normal, tangent).normalize()
                for (let j = 0; j <= 8; j++) {
                    const angle = (j / 8) * 2 * Math.PI
                    v.copy(c)
                        .addScaledVector(side, -w * Math.cos(angle))
                        .addScaledVector(normal, r * Math.sin(angle))
                    p.setXYZ(i * 9 + j, v.x, v.y, v.z)
                }
            }
            g.computeVertexNormals()
            add(g, color)
        }
    }
    const g = new BufferGeometry()
    g.setAttribute('position', new Float32BufferAttribute(positions, 3))
    g.setAttribute('normal', new Float32BufferAttribute(normals, 3))
    g.setAttribute('color', new Float32BufferAttribute(colors, 3))
    return g
}

// Shoulder clearance measured against the bundled clothed rigs, in their
// idle stance. Unrecognised local skeletons retain their own accessories.
const fit = new Map<string, [number, number]>([
    ['afrof01_g2.glb', [0.082, 0.157]],
    ['asiaf01_g2.glb', [0.103, 0.151]],
    ['asiam01_g2.glb', [0.123, 0.139]],
    ['afrom01_g2.glb', [0.126, 0.149]],
])
export function packColor(id: number) {
    return colors[Math.floor(id * 0.61803398875 * colors.length) % colors.length]
}

export class Backpacks {
    private shapes = new Map<string, BufferGeometry>()
    private fabric = new MeshStandardMaterial({ vertexColors: true, roughness: 0.86 })
    attach(body: Object3D, path: string, type: Backpack, id: number) {
        const shape = fit.get(path.split('/').pop()!)
        const joint = body.getObjectByName('crl_spine01__C')
        if (!shape || !joint) return
        const color = packColor(id)
        const key = [type, color, ...shape].join(':')
        let g = this.shapes.get(key)
        if (!g) {
            g = packShape(type, color, ...shape)
            this.shapes.set(key, g)
        }
        const mesh = new Mesh(g, this.fabric)
        mesh.name = type
        mesh.castShadow = mesh.receiveShadow = true
        mesh.rotation.x = -Math.PI / 2 - 0.272
        joint.add(mesh)
    }
    dispose() {
        for (const g of this.shapes.values()) g.dispose()
        this.fabric.dispose()
        this.shapes.clear()
    }
}
