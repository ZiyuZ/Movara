import {
    Color,
    Mesh,
    type Material,
    MeshPhysicalMaterial,
    MeshStandardMaterial,
    type Object3D,
} from 'three'
import { MeshStandardNodeMaterial } from 'three/webgpu'
import { materialColor, mix, smoothstep, texture, uniform, uv, vec3 } from 'three/tsl'

import { finishes } from '@/store/actorAssets'
import type { EntitySnapshot } from '@/generated'

const paints = finishes.map(([, color]) => color)
const carPaints = paints.map((color) => new Color(color))
export const deliveryYellow = new Color('#e5a326')
export const sharedBlue = new Color('#1fa5cb')
const frames = [...carPaints, sharedBlue]
const hash = (id: number) => Math.imul(id, 0x9e3779b1) >>> 0
const frameIndex = (e: EntitySnapshot) =>
    e.rider?.kind === 'SharedBike' ? paints.length : (e.id + 1) % paints.length

export const frameColor = (e: EntitySnapshot) => frames[frameIndex(e)]
export const carColor = (id: number, paint = hash(id) % paints.length) => carPaints[paint]

const fabrics = ['#ffffff', '#c5deed', '#dcc3ad', '#accac3', '#d1aab6']
// The distant silhouette uses the dominant coat colour from each bundled atlas.
export const walkers = [
    ['asiaf01_g2', '#676a6d'],
    ['asiam01_g2', '#b38b36'],
    ['afrom01_g2', '#364963'],
    ['afrof01_g2', '#a34037'],
]
const coats = walkers.map(([, base]) =>
    fabrics.map((tint) => new Color(base).multiply(new Color(tint))),
)
export const coatColor = (id: number) => coats[(id - 1) % coats.length][hash(id) % fabrics.length]

// Recolour frame enamel while retaining shading and decals.
function cycleMaterials(mat: MeshStandardMaterial) {
    const { r, g, b } = materialColor
    const mask = smoothstep(0.006, 0.023, g.sub(r.max(b)))
    const shading = g.mul(12).min(1.4)
    return frames.map((color) => {
        const finish = new MeshStandardNodeMaterial({
            map: mat.map,
            normalMap: mat.normalMap,
            roughnessMap: mat.roughnessMap,
            metalnessMap: mat.metalnessMap,
            aoMap: mat.aoMap,
            roughness: mat.roughness,
            side: mat.side,
            metalness: mat.metalness,
        })
        finish.colorNode = mix(materialColor.rgb, uniform(color).mul(shading), mask)
        return finish
    })
}

// Keep texture ownership on the original template. Each finish is shared
// across its instances and keeps the original UVs, AO and normal maps.
export class ActorMaterials {
    private variants = new Map<MeshStandardMaterial, Material[]>()

    prepare(mesh: Mesh, human: boolean, vehicle: boolean) {
        const mat = mesh.material
        if (!(mat instanceof MeshStandardMaterial) || this.variants.has(mat)) return
        if (mat.name === 'city-bicycle_body1') {
            this.variants.set(mat, cycleMaterials(mat))
            return
        }
        if (human) {
            if (/Eye_/.test(mat.name)) mat.roughness = 0.16
            if (/Hair/.test(mat.name)) mat.roughness = Math.max(mat.roughness, 0.52)
            // Only tint the jacket quadrant, preserving hair alpha and skin tone.
            if (mat.name === 'Gen2' && mat.map) {
                const albedo = texture(mat.map)
                const jacket = uv().x.greaterThan(0.5).and(uv().y.lessThan(0.5))
                this.variants.set(
                    mat,
                    fabrics.map((tint) => {
                        const cloth = new MeshStandardNodeMaterial({
                            map: mat.map,
                            normalMap: mat.normalMap,
                            roughnessMap: mat.roughnessMap,
                            aoMap: mat.aoMap,
                            aoMapIntensity: mat.aoMapIntensity,
                            normalScale: mat.normalScale,
                            alphaTest: mat.alphaTest,
                            roughness: mat.roughness,
                            side: mat.side,
                            metalness: 0,
                        })
                        cloth.opacityNode = albedo.a
                        cloth.colorNode = albedo.rgb.mul(
                            jacket.select(uniform(new Color(tint)).rgb, vec3(1)),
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
        const colours = /CarExterior/.test(mat.name)
            ? [null]
            : mat.map && mat.name !== 'paint'
              ? [null, ...paints]
              : paints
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
                    if (mat.name !== 'paint') coat.map = null
                    coat.metalness = 0.44
                    coat.roughness = 0.29
                    coat.color.set(color)
                }
                return coat
            }),
        )
    }

    apply(body: Object3D, entity: EntitySnapshot) {
        if (!this.variants.size) return
        const factory = entity.kind === 'EgoVehicle'
        let repaint: ((index?: number) => void) | undefined
        body.traverse((o) => {
            if (!(o instanceof Mesh)) return
            const options = this.variants.get(o.material)
            if (!options) return
            const original = hash(entity.id) % options.length
            if (o.material.name === 'city-bicycle_body1') {
                o.material = options[frameIndex(entity)]
            } else if (o.material.name === 'paint') {
                // Stock cars have a single tintable paint mesh at both levels of detail.
                repaint = (index = original) => {
                    o.material = options[index]
                }
            } else {
                o.material = options[factory && o.material.map ? 0 : original]
            }
        })
        return repaint
    }

    dispose() {
        for (const options of this.variants.values()) for (const m of options) m.dispose()
        this.variants.clear()
    }
}
