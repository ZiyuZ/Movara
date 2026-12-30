import {
    Color,
    DoubleSide,
    Group,
    InstancedMesh,
    Matrix4,
    Mesh,
    MeshStandardMaterial,
    type Object3D,
} from 'three'
import type { EntitySnapshot } from '@/generated'
import { useFleet } from '@/store/actorAssets'
import { fleetColor } from './actorMaterials'
import { initInstanceColors, publishBatch } from './instanceUpdates'

const white = new Color()
type Part = { paint: boolean; factory?: Color; mesh: InstancedMesh }

// Shared rigid poses keep the original wheelbase and body proportions. No
// skeleton, driver, glass sorting or individual wheel updates at this size.
export class FleetLod {
    readonly group = new Group()
    private parts = new Map<string, Part[]>()
    private transform = new Matrix4()

    constructor(source: Group) {
        source.traverse((node) => {
            if (!(node instanceof Mesh)) return
            const { path, paint } = node.userData
            const parts = this.parts.get(path) ?? []
            const material = new MeshStandardMaterial({
                vertexColors: true,
                flatShading: true,
                side: DoubleSide,
                roughness: paint ? 0.31 : 0.56,
                metalness: paint ? 0.42 : 0.12,
            })
            node.material.dispose()
            const mesh = new InstancedMesh(node.geometry, material, 32)
            this.bind(mesh)
            parts.push({
                paint,
                mesh,
                factory: node.userData.factory
                    ? new Color().fromArray(node.userData.factory)
                    : undefined,
            })
            this.parts.set(path, parts)
        })
    }
    private bind(mesh: InstancedMesh) {
        mesh.count = 0
        mesh.userData.actors = []
        mesh.receiveShadow = true
        initInstanceColors(mesh)
        this.group.add(mesh)
    }
    begin() {
        for (const mesh of this.group.children) if (mesh instanceof InstancedMesh) mesh.count = 0
    }
    show(path: string, e: EntitySnapshot, pose: Object3D) {
        const parts = this.parts.get(path)
        if (!parts || !('Rectangle' in e.footprint)) return false
        const { length, width } = e.footprint.Rectangle
        this.transform.makeScale(length, e.height, width).premultiply(pose.matrix)
        for (const part of parts) {
            let mesh = part.mesh
            if (mesh.count === mesh.instanceMatrix.count) {
                const old = mesh
                mesh = part.mesh = new InstancedMesh(old.geometry, old.material, 2 * old.count)
                this.bind(mesh)
                mesh.count = old.count
                mesh.instanceMatrix.array.set(old.instanceMatrix.array)
                mesh.instanceColor!.array.set(old.instanceColor!.array)
                mesh.userData.actors = old.userData.actors
                old.removeFromParent()
                old.dispose()
            }
            const i = mesh.count++
            mesh.setMatrixAt(i, this.transform)
            mesh.setColorAt(
                i,
                part.paint ? fleetColor(e, useFleet.getState().paint, part.factory) : white,
            )
            mesh.userData.actors[i] = e.id
        }
        return true
    }
    end() {
        for (const mesh of this.group.children)
            if (mesh instanceof InstancedMesh) {
                mesh.visible = mesh.count > 0
                if (mesh.visible) publishBatch(mesh)
            }
    }
}
