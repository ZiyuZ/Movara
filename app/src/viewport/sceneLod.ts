import { Box3, Mesh, type Object3D, Sphere } from 'three'
import type { StreetVisibility } from './streetVisibility'
import { shadowOnly } from './daylight'

// Layer zero is shared. The driver's mirrors have their own resolution and
// always use the base shell. Keep the same caster through every LOD change.
export const mainOnly = 1
export const reflectionOnly = 2

type Pair = { base?: Object3D; fine?: Object3D; feature: number }

export function sceneLod(root: Object3D) {
    const groups = new Map<string, Pair>()
    root.traverse((node) => {
        const spec = node.userData.movaraLod
        if (
            !spec ||
            typeof spec.group !== 'string' ||
            !Number.isFinite(spec.feature) ||
            spec.feature <= 0
        )
            return
        const pair: Pair = groups.get(spec.group) ?? { feature: spec.feature }
        if (spec.level === 'base') pair.base = node
        if (spec.level === 'fine') pair.fine = node
        groups.set(spec.group, pair)
    })
    const levels: { fine: Object3D; shells: Mesh[]; feature: number; bounds: Sphere }[] = []
    for (const { base, fine, feature } of groups.values()) {
        if (!base || !fine) continue
        const bounds = new Box3()
            .setFromObject(base)
            .union(new Box3().setFromObject(fine))
            .getBoundingSphere(new Sphere())
        const shells: Mesh[] = []
        base.traverse((mesh) => {
            if (mesh instanceof Mesh) {
                mesh.layers.enable(shadowOnly)
                mesh.layers.enable(reflectionOnly)
                shells.push(mesh)
            }
        })
        fine.traverse((mesh) => {
            if (mesh instanceof Mesh) {
                mesh.layers.set(mainOnly)
                mesh.castShadow = false
            }
        })
        fine.visible = false
        levels.push({ fine, shells, feature, bounds })
    }
    if (!levels.length) return
    return (views: StreetVisibility) => {
        for (const { fine, shells, feature, bounds } of levels) {
            const near = views.detail(bounds, feature, fine.visible)
            if (fine.visible === near) continue
            fine.visible = near
            for (const mesh of shells) {
                if (near) mesh.layers.disable(0)
                else mesh.layers.enable(0)
            }
        }
    }
}
