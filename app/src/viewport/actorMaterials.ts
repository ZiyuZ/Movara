import {
    Color,
    Mesh,
    type Material,
    MeshPhysicalMaterial,
    MeshStandardMaterial,
    type Object3D,
} from 'three'
import { MeshStandardNodeMaterial } from 'three/webgpu'
import { attribute, materialColor, mix, uniform, vec3 } from 'three/tsl'

const paints = ['#b7c3cd', '#36597b', '#e6e5df', '#872e32', '#575c62', '#253548', '#b3a698']
const fabrics = ['#ffffff', '#c5deed', '#dcc3ad', '#accac3', '#d1aab6']

// Keep texture ownership on the original template. Each finish is shared
// across its instances and keeps the original UVs, AO and normal maps.
export class ActorMaterials {
    private variants = new Map<MeshStandardMaterial, Material[]>()

    prepare(mesh: Mesh, human: boolean, vehicle: boolean) {
        const mat = mesh.material
        if (!(mat instanceof MeshStandardMaterial) || this.variants.has(mat)) return
        if (human) {
            if (/Eye_/.test(mat.name)) mat.roughness = 0.16
            if (/Hair/.test(mat.name)) mat.roughness = Math.max(mat.roughness, 0.52)
            // Single-atlas people carry a garment mask in bind space. Tint
            // the coat without discolouring the face, hands or trousers.
            if (mesh.geometry.hasAttribute('_cloth')) {
                this.variants.set(
                    mat,
                    fabrics.map((tint) => {
                        const cloth = new MeshStandardNodeMaterial({
                            map: mat.map,
                            normalMap: mat.normalMap,
                            roughnessMap: mat.roughnessMap,
                            roughness: mat.roughness,
                            side: mat.side,
                            metalness: 0,
                        })
                        cloth.colorNode = materialColor.rgb.mul(
                            mix(vec3(1), uniform(new Color(tint)), attribute('_cloth', 'float')),
                        )
                        return cloth
                    }),
                )
            } else if (/_(Shirt|Jacket|Dress)/.test(mat.name)) {
                this.variants.set(
                    mat,
                    fabrics.map((tint) => {
                        const cloth = mat.clone()
                        cloth.color.multiply(new Color(tint))
                        cloth.metalness = 0
                        return cloth
                    }),
                )
            }
        }
        if (!vehicle || !/^(paint$|MI_CarPaint|MI_.*_CarExterior)/.test(mat.name)) return
        // An entire body atlas can include glass, rubber and lights.
        // Only solid paint panels may be recoloured.
        const colours = /CarExterior/.test(mat.name) ? [null] : mat.map ? [null, ...paints] : paints
        this.variants.set(
            mat,
            colours.map((color) => {
                const coat = new MeshPhysicalMaterial({
                    map: mat.map,
                    normalMap: mat.normalMap,
                    roughnessMap: mat.roughnessMap,
                    aoMap: mat.aoMap,
                    metalnessMap: mat.metalnessMap,
                    color: mat.color,
                    roughness: mat.roughness,
                    metalness: mat.metalness,
                    side: mat.side,
                    clearcoat: 0.83,
                    clearcoatRoughness: 0.145,
                })
                if (color) {
                    coat.map = null
                    coat.metalness = 0.44
                    coat.roughness = 0.29
                    coat.color.set(color)
                }
                return coat
            }),
        )
    }

    apply(body: Object3D, id: number, factory: boolean) {
        if (!this.variants.size) return
        const hash = Math.imul(id, 0x9e3779b1) >>> 0
        body.traverse((o) => {
            if (!(o instanceof Mesh)) return
            const options = this.variants.get(o.material)
            if (options) o.material = options[factory && o.material.map ? 0 : hash % options.length]
        })
    }

    dispose() {
        for (const options of this.variants.values()) for (const m of options) m.dispose()
        this.variants.clear()
    }
}
