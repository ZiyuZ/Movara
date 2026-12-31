import { FleetLod } from './fleetLod'
import { packaged, readModel } from '@/api/modelFiles'
import { tileReader } from './sceneTiles'
import { VehicleTemplates, type TemplateLease } from './vehicleTemplates'
import { estimateBytesUsed } from 'three/addons/utils/BufferGeometryUtils.js'
import { parseModel } from './modelImages'
import { demo, packages } from '@/wasm/transport'
import { actorPaths, passat, useFleet, vehiclePath, type ActorFolder } from '@/store/actorAssets'
import { afterCrash, doorScene } from '@/store/afterCrash'
import { exitCar } from './afterCrash'
import {
    fleetFile,
    stockDetail,
    defaults,
    detailPath,
    projectVehicles,
    workshopDetail,
    carlaCars,
} from '@/lib/streetFiles'
import { ActorMaterials } from './actorMaterials'
import { ParkedVehicles } from './parkedVehicles'
import { walkerIndex } from './vehicleIdentity'
import { Backpacks } from './backpacks'
import { frames, poweredStyle } from './twoWheelers'
import { seated } from './seated'
import { cars } from './carCatalog'
import { fitCar } from './carFixtures'
import { doorRig } from './vehicleDoors'
import { startLoading } from '@/store/loading'
import {
    type AnimationAction,
    AnimationClip,
    AnimationMixer,
    Box3,
    Color,
    Group,
    InstancedMesh,
    LoadingManager,
    Material,
    Matrix4,
    MathUtils,
    Mesh,
    MeshStandardMaterial,
    Object3D,
    Quaternion,
    SkinnedMesh,
    Sphere,
    Texture,
    Vector3,
} from 'three'
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js'
import { clone } from 'three/addons/utils/SkeletonUtils.js'
import { manifestUrl } from '@/api/http'
import { PersonDetail } from './personDetail'
import { MeshReduction } from './meshReduction'
import { vehicleShadow } from './vehicleShadow'
import type { AssetManifest, EntitySnapshot } from '@/generated'

type Category = Exclude<keyof AssetManifest, 'animations' | 'scenes' | 'orthophotos'>
export type BikeFit = {
    lean?: number
    seat: Vector3
    hand: Vector3
    crank: Vector3
    left: Vector3
    right: Vector3
}
type Template = {
    scene: Group
    livery?: Color
    size: Vector3
    offset: Vector3
    angle: number
    clips: AnimationClip[]
    strides?: Awaited<ReturnType<typeof measureStride>>[]
    bike?: BikeFit
    fixtures?: ReturnType<typeof fitCar>
    shadow?: ReturnType<typeof vehicleShadow>
    materials: ActorMaterials
}
export function release(scene: Object3D, shared = false) {
    const textures = new Set<Texture>(),
        materials = new Set<Material>()
    scene.traverse((o) => {
        if (o instanceof SkinnedMesh) o.skeleton.dispose()
        if (o instanceof InstancedMesh) o.dispose()
        if (shared || !(o instanceof Mesh)) return
        o.geometry.dispose()
        for (const mat of Array.isArray(o.material) ? o.material : [o.material]) materials.add(mat)
    })
    for (const mat of materials) {
        for (const t of Object.values(mat)) if (t instanceof Texture) textures.add(t)
        mat.dispose()
    }
    for (const t of textures) {
        t.dispose()
        if (t.image instanceof ImageBitmap) t.image.close()
    }
}
let decoder: typeof import('three/addons/libs/meshopt_decoder.module.js').MeshoptDecoder | undefined
let decoderUsers = 0
const yieldFrame = () => new Promise<void>((resolve) => requestAnimationFrame(() => resolve()))
export async function load(path: string, signal: AbortSignal, file?: File | ArrayBuffer) {
    const manager = new LoadingManager()
    manager.setURLModifier((uri) => {
        if (!/^(blob:|data:)/.test(uri)) throw Error('Expected a self-contained GLB')
        return uri
    })
    const bytes =
        file instanceof ArrayBuffer
            ? file
            : await (file ? file.arrayBuffer() : readModel(path, signal))
    await yieldFrame()
    signal.throwIfAborted()
    const loader = new GLTFLoader(manager)
    // A local folder and its exported ZIP must accept the same GLB
    // extensions. Decode by file contents, independent of its path.
    if (!decoder) {
        const { MeshoptDecoder } = await import('three/addons/libs/meshopt_decoder.module.js')
        signal.throwIfAborted()
        if (!decoder) {
            MeshoptDecoder.useWorkers(1)
            decoder = MeshoptDecoder
        }
    }
    loader.setMeshoptDecoder(decoder)
    return parseModel(loader, bytes, signal)
}

const point = new Vector3(),
    up = new Vector3(0, 1, 0)
// Measure each vertex once, before the template is published. In particular,
// never run a full skinning pass inside the first visible frame of a walker.
async function bounds(scene: Group, human: boolean, signal: AbortSignal) {
    const meshes: Mesh[] = []
    scene.traverse((node) => {
        if (node instanceof Mesh) meshes.push(node)
    })
    const box = new Box3()
    let deadline = performance.now() + 3
    for (const mesh of meshes) {
        const local = new Box3()
        const samples: number[] = []
        const feet = human && mesh instanceof SkinnedMesh
        const count = mesh.geometry.attributes.position.count
        for (let i = 0; i < count; i++) {
            if (i % 1024 === 0 && performance.now() >= deadline) {
                await yieldFrame()
                signal.throwIfAborted()
                deadline = performance.now() + 3
            }
            mesh.getVertexPosition(i, point)
            local.expandByPoint(point)
            point.applyMatrix4(mesh.matrixWorld)
            box.expandByPoint(point)
            if (feet && point.y < 0.035) samples.push(i)
        }
        // SkinnedMesh.copy carries the sphere to each clone. Otherwise Three skins
        // the entire mesh synchronously on the first frustum test of every actor.
        if (mesh instanceof SkinnedMesh) {
            mesh.boundingSphere = local.getBoundingSphere(new Sphere())
            mesh.boundingSphere.radius *= human ? 1.5 : 1.1
        }
        if (feet) {
            const stride = Math.max(1, Math.ceil(samples.length / 60))
            soleCache.set(
                mesh.geometry,
                samples.filter((_, i) => i % stride === 0),
            )
        }
    }
    return box
}

async function prepare(
    scene: Group,
    kind: Category,
    clips: AnimationClip[],
    path: string,
    signal: AbortSignal,
): Promise<Template | undefined> {
    const panels =
        kind === 'vehicles' && path.endsWith('/' + passat)
            ? (await import('./passat')).preparePassat(scene)
            : undefined
    const car = kind === 'vehicles' ? cars[path.slice(path.lastIndexOf('/') + 1, -4)] : undefined
    scene.updateMatrixWorld(true)
    // Bounding boxes have no front/back polarity. Measure semantic joints in bind space.
    const names =
        kind === 'vehicles'
            ? ['Wheel_Front_Left', 'Wheel_Rear_Left']
            : kind === 'two_wheelers'
              ? ['FrontWheelGeo', 'RearWheelGeo']
              : ['crl_toeEnd__L', 'crl_foot__L']
    const [front, back] = names.map((n) => scene.getObjectByName(n))
    if (!front || !back) return
    const direction = front.getWorldPosition(new Vector3()).sub(back.getWorldPosition(point))
    if (kind === 'vehicles') {
        // Front and rear track widths can differ, especially on dual-tyre
        // trucks. Measure heading between axle centres, not along one side.
        const rightFront = scene.getObjectByName('Wheel_Front_Right')
        const rightRear = scene.getObjectByName('Wheel_Rear_Right')
        if (rightFront && rightRear) {
            direction.add(rightFront.getWorldPosition(point)).sub(rightRear.getWorldPosition(point))
        }
    }
    const human = kind === 'pedestrians'
    const angle = human
        ? (Math.sign(direction.z) * Math.PI) / 2
        : Math.atan2(direction.z, direction.x)
    const box = await bounds(scene, human, signal)
    const size = box.getSize(new Vector3()),
        offset = box.getCenter(new Vector3()).negate()
    offset.y = -box.min.y
    const model = scene.userData.movaraVehicle
    if (kind === 'vehicles' && model?.version === 1) {
        // The bounds include mirrors, roof signs and other attachments.
        // Scale the car to its nominal body envelope at the ground origin.
        size.set(model.length, model.height, model.width)
        offset.set(0, 0, 0)
    }
    if (!Number.isFinite(size.length()) || Math.min(size.x, size.y, size.z) <= 0) return
    if (human) {
        if (
            clips.length < 3 ||
            clips.some((c) => c.tracks.some((t) => !scene.getObjectByName(t.name.split('.')[0])))
        )
            return
        offset.x = offset.z = 0
    }
    const materials = new ActorMaterials()
    scene.traverse((o) => {
        if (!(o instanceof Mesh)) return
        o.castShadow = o.receiveShadow = true
        const mat = o.material
        if (mat instanceof MeshStandardMaterial) {
            for (const map of [mat.map, mat.normalMap, mat.roughnessMap]) {
                if (map) map.anisotropy = 4
            }
            mat.metalness = Math.min(mat.metalness, human ? 0.05 : mat.metalnessMap ? 1 : 0.43)
            mat.roughness = Math.max(0.28, mat.roughness)
            if (mat.name === 'Plate') {
                mat.emissiveMap = mat.map
                mat.emissive.setScalar(0.18)
            }
            if (mat.name === 'MI_Glass') {
                mat.roughness = 0.12
                mat.transparent = true
                mat.opacity = model ? 0.48 : 0.26
                mat.depthWrite = false
                o.castShadow = false
            }
            if (kind === 'two_wheelers' && mat.name === 'MI_White' && !mat.map) {
                mat.color.set('#48728c')
                mat.roughness = Math.max(mat.roughness, 0.35)
            }
            if (car && /CarPaint/i.test(mat.name)) {
                if (!mat.map) mat.color.set(car.paint)
                mat.roughness = 0.255
            }
            materials.prepare(o, human, kind === 'vehicles')
        }
    })
    const fixtures =
        kind === 'vehicles'
            ? fitCar(scene, car, box.getCenter(new Vector3()), size, panels)
            : undefined
    const anchor = (name: string) =>
        scene
            .getObjectByName(name)
            ?.getWorldPosition(new Vector3())
            .add(offset)
            .applyAxisAngle(up, angle)
            .multiplyScalar(Math.min(1.85 / size.x, 1.065 / size.y))
    if (kind !== 'two_wheelers') {
        const shadow = model?.version === 1 && path.startsWith('assets/vehicles/')
            ? vehicleShadow(scene) : undefined
        // A project can replace a stock GLB with a local livery. Retain its
        // dominant colour when the detailed mesh is outside the draw budget.
        const livery =
            model?.version === 1 && typeof model.livery === 'string' && /^#[0-9a-f]{6}$/i.test(model.livery)
                ? new Color(model.livery)
                : undefined
        return { scene, size, offset, angle, clips, fixtures, materials, shadow, livery }
    }
    const seat = anchor('Seat'),
        hand = anchor('HandlerRightSocket'),
        crank = anchor('PedalsGeo'),
        left = anchor('LeftPedalGeo'),
        right = anchor('RightPedalGeo')
    const bike =
        seat && hand && crank && left && right ? { seat, hand, crank, left, right } : undefined
    if (!bike) return
    return {
        scene,
        size,
        offset,
        angle,
        clips,
        materials,
        bike,
    }
}

// Sample the sole in bind pose once. Reusing these vertices avoids recomputing a
// full animated bounding box, including the thousands of face vertices, every tick.
const soleCache = new WeakMap<SkinnedMesh['geometry'], number[]>()
// Integrate the supporting foot's backwards travel over the *whole* clip.
// Gen2 clips contain multiple steps and their stance speed is not uniform.
async function measureStride(
    body: Object3D,
    clip: AnimationClip,
    angle: number,
    signal: AbortSignal,
) {
    const feet = ['crl_foot__L', 'crl_foot__R'].map((name) => body.getObjectByName(name))
    if (!feet[0] || !feet[1]) throw new Error('Missing foot bone')
    const mixer = new AnimationMixer(body)
    const action = mixer.clipAction(clip).play()
    // The clips have different lengths. Include each original keyframe and
    // two intermediate poses so the distance table follows the actual spline.
    const frames = 3 * Math.max(...clip.tracks.map((track) => track.times.length - 1))
    const samples: Vector3[][] = []
    let deadline = performance.now() + 3
    for (let i = 0; i < frames; i++) {
        if (performance.now() >= deadline) {
            await yieldFrame()
            signal.throwIfAborted()
            deadline = performance.now() + 3
        }
        action.time = (clip.duration * i) / frames
        mixer.update(0)
        samples.push(
            feet.map((foot) => foot!.getWorldPosition(new Vector3()).applyAxisAngle(up, angle)),
        )
    }
    mixer.stopAllAction()
    mixer.uncacheRoot(body)
    const floor = Math.min(...samples.flat().map((foot) => foot.y))
    const grounded = samples.map((pair) => Math.min(pair[0].y, pair[1].y) < floor + 0.032)
    const flight = samples.map(
        (pair) => MathUtils.smoothstep(Math.min(pair[0].y, pair[1].y) - floor, 0.065, 0.22) * 0.072,
    )
    flight.push(flight[0])
    const deltas = samples.map((pair, i) => {
        const next = samples[(i + 1) % frames]
        const side = pair[0].y + next[0].y < pair[1].y + next[1].y ? 0 : 1
        return pair[side].x - next[side].x
    })
    // Bridge flight phases with the median support speed.
    const contact = deltas.filter((d, i) => grounded[i] && d > 0).sort((a, b) => a - b)
    if (!contact.length) throw new Error('No support phase in ' + clip.name)
    const median = contact[Math.floor(contact.length / 2)]
    const distance = new Float64Array(frames + 1)
    // In toe-off the ankle may move forwards while the sole is planted.
    // Keep time monotone and compensate this residual in the visual root only.
    const offset = new Float64Array(frames + 1)

    for (let i = 0; i < frames; i++) {
        const step = grounded[i] ? MathUtils.clamp(deltas[i], median * 0.5, median * 1.65) : median
        distance[i + 1] = distance[i] + step
    }
    // Solve the cyclic recurrence so toe-off compensation wraps without a jump.
    let decay = 1
    for (let i = 0; i < frames; i++) {
        if (grounded[i]) offset[i + 1] = offset[i] + deltas[i] - (distance[i + 1] - distance[i])
        else {
            offset[i + 1] = offset[i] * 0.72
            decay *= 0.72
        }
    }
    if (decay < 1) {
        let correction = offset[frames] / (1 - decay)
        for (let i = 0; i <= frames; i++) {
            offset[i] += correction
            if (!grounded[i]) correction *= 0.72
        }
    }
    return {
        stride: distance[frames],
        sample(phase: number, action: AnimationAction, lift?: { value: number }) {
            const d = phase * distance[frames]
            let lo = 0,
                hi = frames
            while (hi - lo > 1) {
                const m = (hi + lo) >> 1
                if (distance[m] <= d) lo = m
                else hi = m
            }
            const fraction = (d - distance[lo]) / (distance[hi] - distance[lo])
            if (lift) lift.value = MathUtils.lerp(flight[lo], flight[hi], fraction)
            action.time = ((lo + fraction) * clip.duration) / frames
            return offset[lo] + fraction * (offset[hi] - offset[lo])
        },
    }
}
function gait(body: Object3D, template: Template, id: number) {
    const { clips, angle, strides } = template
    if (!strides) return
    const [walking, running] = strides
    const offset = MathUtils.euclideanModulo(id * 0.618033989, 1)
    let phase = offset,
        previous = 0,
        lastTime = -Infinity,
        moving = 0,
        run = 0
    const soles: { mesh: SkinnedMesh; indices: number[] }[] = []
    const inverse = new Matrix4()
    body.updateMatrixWorld(true)
    body.traverse((mesh) => {
        if (!(mesh instanceof SkinnedMesh)) return
        const indices = soleCache.get(mesh.geometry)
        if (indices?.length) soles.push({ mesh, indices })
    })
    const mixer = new AnimationMixer(body)
    const lift = { value: 0 }
    const shoes = ['L', 'R'].flatMap((side) => {
        const ankle = body.getObjectByName('crl_foot__' + side)
        const toe = body.getObjectByName('crl_toeEnd__' + side)
        return ankle && toe ? [{ ankle, toe }] : []
    })
    const toePosition = new Vector3()
    const actions = clips.slice(0, 3).map((c) => mixer.clipAction(c).play())
    return {
        mixer,
        contacts(scale: number, emit: GroundContact) {
            for (const { ankle, toe } of shoes) {
                // Reuse the pose from update(). Its world matrices predate
                // sole correction, so apply the corrected body offset here.
                point.setFromMatrixPosition(ankle.matrixWorld)
                    .lerp(toePosition.setFromMatrixPosition(toe.matrixWorld), 0.37)
                    .applyMatrix4(inverse)
                    .add(body.position)
                    .applyAxisAngle(up, angle)
                    .multiplyScalar(scale)
                const weight = 1 - MathUtils.smoothstep(point.y, 0.075, 0.23)
                if (weight > 0.01) emit(point.x, point.z, 0.43 * weight, 0.28 * weight)
            }
        },
        update(speed: number, travel: number, time: number, scale: number, gaitWeight = 1) {
            // Blend poses on the simulation clock. Seeking or rewinding snaps to the recorded gait.
            const dt = time - lastTime
            const weight = dt < 0 || dt > 0.3 ? 1 : 1 - Math.exp(-dt * 18)
            lastTime = time
            moving = MathUtils.lerp(moving, MathUtils.smoothstep(speed, 0.03, 0.42), weight)
            run = MathUtils.lerp(run, MathUtils.smoothstep(speed, 1.9, 3.3), weight)
            actions[0].weight = (1 - moving) * gaitWeight
            actions[1].weight = (moving - run) * gaitWeight
            actions[2].weight = run * gaitWeight
            const stride = scale * MathUtils.lerp(walking.stride, running.stride, run)
            phase = MathUtils.euclideanModulo(phase + (travel - previous) / stride, 1)
            previous = travel
            actions[0].time = (time + offset * clips[0].duration) % clips[0].duration
            const walkShift = walking.sample(phase, actions[1])
            const runShift = running.sample(phase, actions[2], lift)
            body.position.z =
                Math.sign(angle) * (actions[1].weight * walkShift + actions[2].weight * runShift)
            mixer.update(0)
            // Refresh the new actor pose, then let SkinnedMesh update its inverse bind matrix.
            body.parent?.updateWorldMatrix(true, false)
            body.updateMatrixWorld(true)
            inverse.copy(body.matrixWorld).invert()
            let floor = Infinity
            for (const { mesh, indices } of soles) {
                for (const i of indices)
                    floor = Math.min(
                        floor,
                        mesh
                            .getVertexPosition(i, point)
                            .applyMatrix4(mesh.matrixWorld)
                            .applyMatrix4(inverse).y,
                    )
            }
            // A running stride includes flight. Pinning the lowest sole through it collapses the hips.
            if (Number.isFinite(floor)) body.position.y = actions[2].weight * lift.value - floor
        },
    }
}

type GroundContact = (x: number, z: number, length: number, width: number) => void

function instance(template: Template, entity: EntitySnapshot, detail: PersonDetail) {
    const { id } = entity
    const root = new Group(),
        basis = new Group(),
        body = clone(template.scene)
    const repaint = template.materials.apply(body, entity)
    const walk = gait(body, template, id)
    let setLevel = walk && detail.bind(body)
    const wheels: {
        node: Object3D
        rest: Quaternion
        up: Vector3
        axis: Vector3
        radius: number
        front: boolean
        center: Vector3
    }[] = []
    body.traverse((node) => {
        if (!/^(Wheel_(Front|Middle|Rear)_(Left|Right)|(Front|Rear)WheelGeo)$/.test(node.name))
            return
        const axis = new Vector3(0, 0, 1).applyQuaternion(
            node.getWorldQuaternion(new Quaternion()).invert(),
        )
        const radius = node.getWorldPosition(point).y + template.offset.y
        if (radius > 0.1)
            wheels.push({
                node,
                rest: node.quaternion.clone(),
                up: up
                    .clone()
                    .applyQuaternion(node.parent!.getWorldQuaternion(new Quaternion()).invert()),
                axis,
                radius,
                center: point.clone().add(template.offset).applyAxisAngle(up, template.angle),
                front: node.name.includes('Front'),
            })
    })
    basis.rotation.y = template.angle
    body.position.copy(template.offset)
    root.add(basis)
    basis.add(body)
    const crank = template.bike && body.getObjectByName('PedalsGeo')
    const pedal = crank && {
        node: crank,
        platforms: crank.children
            .filter((o) => /^(Left|Right)PedalGeo$/.test(o.name))
            .map((node) => ({ node, rest: node.quaternion.clone() })),
        rest: crank.quaternion.clone(),
        axis: new Vector3(0, 0, 1).applyQuaternion(
            crank.getWorldQuaternion(new Quaternion()).invert(),
        ),
    }
    const lamps = template.fixtures?.bind(body)
    const driver = template.fixtures?.driver(body)
    let person: ReturnType<typeof seated> | undefined
    function occupy(human: Template | undefined, travel: number, speed: number) {
        if (human && !person) {
            person = seated(human.scene, human.angle, template.bike)
            setLevel = detail.bind(person.root, !!driver)
            human.materials.apply(person.root, entity)
            if (driver) {
                person.root.position.add(driver.position)
                driver.parent!.add(person.root)
            } else {
                // Seat and pedal coordinates already include the bike's display scale.
                const mount = new Group()
                mount.scale.setScalar(1 / root.scale.x)
                root.add(mount)
                mount.add(person.root)
            }
            person.root.traverse((o) => {
                o.userData.actor = root.userData.actor
            })
        }
        if (driver) driver.visible = !human
        if (person) {
            person.root.visible = !!human
            if (human) person.pedal?.((travel * 2 * Math.PI) / 3.7, speed)
        }
        return !!human
    }
    let exit: ReturnType<typeof leave> | undefined
    function leave(human: Template, width: number) {
        const standing = new Group()
        const actor = clone(human.scene)
        human.materials.apply(actor, entity)
        const motion = gait(actor, human, id)!
        actor.rotation.y = human.angle
        standing.add(actor)
        standing.scale.setScalar(1.74 / human.size.y)
        const door = exitCar(root, person!.root, standing, width, body, motion.mixer, human.clips)
        return {
            update: (t: number, rear: boolean) => door.update(t, rear, motion.update),
            dispose() {
                door.dispose()
                motion.mixer.stopAllAction()
                motion.mixer.uncacheRoot(actor)
                release(standing, true)
            },
        }
    }
    function resetDriver() {
        exit?.dispose()
        exit = undefined
    }
    function stepOut(human: Template | undefined, run: string) {
        const cue = afterCrash
        if (
            cue &&
            cue.run === run &&
            (id === cue.rear || id === cue.front) &&
            person &&
            human?.strides &&
            human.clips.some((clip) => clip.name === 'stand') &&
            'Rectangle' in entity.footprint
        ) {
            exit ??= leave(human, entity.footprint.Rectangle.width)
            exit.update((performance.now() - cue.start) / 1000, id === cue.rear)
        } else if (exit) resetDriver()
    }
    return {
        root,
        body,
        walk,
        wheels,
        template,
        pedal,
        lamps,
        doors: entity.vehicle_model && doorRig(body),
        shadow: template.shadow?.bind(body),
        headsign: entity.headsign,
        backpack: entity.backpack,
        repaint,
        occupy,
        detail: (distanceSq: number) => setLevel?.(distanceSq),
        hasRider: false,
        stepOut,
        resetDriver,
    }
}
type Instance = ReturnType<typeof instance>
const spin = new Quaternion()

function disposeTemplate(model: Template) {
    release(model.scene)
    model.shadow?.dispose()
    model.materials.dispose()
}

// Count shared buffers and textures once per template, allowing for CPU and
// GPU copies and mipmaps. The idle budget excludes live viewport resources.
function vehicleBytes(model: Template) {
    const geometry = new Set<Mesh['geometry']>()
    const textures = new Set<Texture>()
    model.scene.traverse((node) => {
        if (!(node instanceof Mesh)) return
        geometry.add(node.geometry)
        const materials = Array.isArray(node.material) ? node.material : [node.material]
        for (const mat of materials) {
            for (const texture of Object.values(mat)) if (texture instanceof Texture) textures.add(texture)
        }
    })
    let bytes = model.shadow?.bytes ?? 0
    for (const g of geometry) bytes += 2 * estimateBytesUsed(g)
    for (const map of textures) {
        const image = map.image as { width: number; height: number } | undefined
        if (image) bytes += 10 * image.width * image.height
    }
    return bytes
}

const cachedVehicle = tileReader(readModel, load, 32 * 1024 * 1024)
const decoded = new VehicleTemplates<Template>(128 * 1024 * 1024, 24, vehicleBytes, disposeTemplate)

async function decodeVehicle(path: string, key: string | File, signal: AbortSignal) {
    const { scene } = await (typeof key === 'string'
        ? cachedVehicle(key, signal)
        : load(path, signal, key))
    let model: Template | undefined
    try {
        await yieldFrame()
        signal.throwIfAborted()
        model = await prepare(scene, 'vehicles', [], path, signal)
        if (!model) throw Error('Invalid vehicle template')
        return model
    } finally {
        if (!model) release(scene)
    }
}

export class ModelLibrary {
    private mounted = new Map<string, string>()
    constructor(
        private folder?: ActorFolder,
        private projectId?: string,
    ) {
        decoderUsers++
        this.group.add(this.parking.group)
    }
    private shared = new Map<string, TemplateLease<Template>>()
    private vehicleKey(path: string) {
        return this.folder?.files.get(path) ?? this.mounted.get(path) ?? (packaged(path) ? path : undefined)
    }
    private read(path: string) {
        const file = this.folder?.files.get(path)
        if (this.folder && !file && !packaged(path)) throw Error('Missing local model')
        const mounted = this.mounted.get(path)
        return load(mounted ?? path, this.abort.signal, file)
    }
    group = new Group()
    private templates = new Map<string, Template>()
    private fleet?: FleetLod
    private completed = 0
    readonly parking = new ParkedVehicles((model, close) => {
        const base = 'assets/vehicles/' + model + '.glb'
        const path = this.preferred(base, close)
        if (this.started && !this.requested.has(path)) this.enqueue(path, 'vehicles')
        const template = this.templates.get(path) ?? this.templates.get(base)
        const shape = template?.scene.userData.movaraVehicle
        return shape?.version === 1 && shape.model === model ? template : undefined
    }, () => this.completed + Number(this.started))
    private detail = new PersonDetail()
    private reductions = new MeshReduction()
    private backpacks = new Backpacks()
    private available: Record<Category, string[]> = {
        vehicles: [],
        two_wheelers: [],
        pedestrians: [],
    }
    private instances = new Map<number, Instance>()
    private dormant = new Map<number, number>()
    private warm?: { path: string; distance: number }
    private abort = new AbortController()
    private requested = new Set<string>()
    private loading = new Set<string>()
    private detailRequests = 0
    private speculative?: string
    private animationFiles: string[] = []
    private clips?: Promise<AnimationClip[]>
    private started = false
    get primed() {
        return this.started && this.foregroundReady && this.buildBudget > 0
    }
    private get foregroundReady() {
        return this.loading.size === (this.speculative ? 1 : 0)
    }
    private queue = {
        people: Promise.resolve(),
        transport: Promise.resolve(),
        detail: Promise.resolve(),
    }
    private progress?: ReturnType<typeof startLoading>
    private enqueue(path: string, kind: Category, background = false) {
        const count =
            kind === 'pedestrians' && !this.requestedAnimations ? 1 + this.animationFiles.length : 1
        if (kind === 'pedestrians') this.requestedAnimations = true
        this.requested.add(path)
        const key = kind === 'vehicles' && this.vehicleKey(path)
        const cached = key && decoded.borrow(key)
        if (cached) {
            this.shared.set(path, cached.lease)
            this.templates.set(path, cached.model)
            this.completed++
            return
        }
        if (!background) {
            if (this.progress) this.progress.add(count)
            else this.progress = startLoading('Loading 3D assets', count)
        }
        this.loading.add(path)
        const line = path.startsWith(stockDetail) || path.startsWith(workshopDetail)
            ? 'detail'
            : kind === 'pedestrians'
              ? 'people'
              : 'transport'
        if (line === 'detail') this.detailRequests++
        if (background) this.speculative = path
        this.queue[line] = this.queue[line].then(async () => {
            try {
                if (!this.abort.signal.aborted) await this.request(path, kind)
            } catch (error) {
                if (!this.abort.signal.aborted)
                    console.warn('Optional GLB unavailable', path, error)
            } finally {
                if (!background) this.progress?.advance()
                this.loading.delete(path)
                if (line === 'detail') this.detailRequests--
                if (background) this.speculative = undefined
                this.completed++
                if (this.foregroundReady) {
                    this.progress?.finish()
                    this.progress = undefined
                }
            }
        })
    }
    private requestedAnimations = false
    async start(bundledOnly: boolean) {
        let paths: ActorFolder['paths'] = defaults
        if (demo && this.projectId) {
            this.mounted = projectVehicles(this.projectId, packages.get(this.projectId)?.vehicles ?? [])
        } else if (!demo) {
            const manifest = await this.remoteManifest().catch(() => undefined)
            if (!bundledOnly)
                paths = this.folder?.paths ?? (manifest ? actorPaths(manifest) : defaults)
            if (this.projectId && manifest)
                this.mounted = projectVehicles(this.projectId, manifest.vehicles)
        }
        if (this.abort.signal.aborted) return
        this.started = true
        this.enqueue(fleetFile, 'vehicles')
        this.animationFiles = paths.animations
        for (const kind of Object.keys(this.available) as Category[]) {
            this.available[kind] = paths[kind].length ? paths[kind] : defaults[kind]
        }
        useFleet.setState({ vehicles: this.available.vehicles, detail: paths.detail })
    }
    private async remoteManifest(): Promise<AssetManifest> {
        const response = await fetch(manifestUrl(this.projectId), {
            signal: this.abort.signal,
        })
        if (!response.ok) throw Error('Unavailable model library')
        return response.json()
    }
    private async motions() {
        const clips: AnimationClip[] = []
        for (const path of this.animationFiles) {
            const gltf = await this.read(path)
            release(gltf.scene)
            this.progress?.advance()
            await yieldFrame()
            const clip = gltf.animations[0]
            if (!clip) return []
            // Gen2 clips can carry child-sized bone translations. Keep the adult bind lengths.
            const tracks = clip.tracks.filter((t) => t.name.endsWith('.quaternion'))
            if (!tracks.length) return []
            clips.push(new AnimationClip(clip.name, clip.duration, tracks))
        }
        return clips
    }
    private async request(path: string, kind: Category) {
        const signal = this.abort.signal
        if (path === fleetFile) {
            const { scene } = await load(path, signal)
            if (signal.aborted) return release(scene)
            this.fleet = new FleetLod(scene)
            this.group.add(this.fleet.group)
            return
        }
        if (kind === 'vehicles') {
            const key = this.vehicleKey(path)
            if (key) {
                const lease = decoded.acquire(key, (abort) => decodeVehicle(path, key, abort))
                this.shared.set(path, lease)
                const model = await lease.ready
                if (signal.aborted) return
                model.shadow?.simplify(this.reductions)
                this.templates.set(path, model)
                return
            }
        }
        const embedded = kind === 'pedestrians' && packaged(path)
        const external =
            kind === 'pedestrians' && !embedded ? await (this.clips ??= this.motions()) : []
        if (signal.aborted) return
        const { scene, animations } = await this.read(path)
        const clips = embedded ? animations : external
        try {
            await yieldFrame()
            const model = !signal.aborted && (await prepare(scene, kind, clips, path, signal))
            if (!model) return
            if (kind === 'pedestrians') {
                model.strides = []
                for (const clip of clips.slice(1, 3)) {
                    await yieldFrame()
                    if (signal.aborted) return
                    model.strides.push(await measureStride(scene, clip, model.angle, signal))
                }
                if (signal.aborted) return
                if (embedded) this.detail.prepare(scene, this.reductions)
            }
            if (!this.reductions.disabled) model.shadow?.simplify(this.reductions)
            this.templates.set(path, model)
        } finally {
            if (!this.templates.has(path)) release(scene)
        }
    }
    fixtures(id: number) {
        return this.instances.get(id)?.template.fixtures
    }
    contacts(id: number, emit: GroundContact) {
        const item = this.instances.get(id)
        if (!item) return
        const { root, walk, wheels } = item
        if (walk) return walk.contacts(root.scale.y, emit)
        for (const { center, radius } of wheels) {
            const length = Math.min(0.76, radius * root.scale.y * 1.8)
            const width = (wheels.length === 2 ? 0.38 : 0.77) * length
            emit(center.x * root.scale.x, center.z * root.scale.z, length, width)
        }
    }
    bikeFit(id: number) {
        const actor = this.instances.get(id)
        return actor?.hasRider ? undefined : actor?.template.bike
    }
    private buildBudget = 0
    private pinned = new Map<number, string>()

    private closeup(base: string) {
        // A package can replace an individual vehicle and its livery. Never
        // silently substitute a factory asset for a project or user model.
        if (this.folder?.files.has(base)) return
        return detailPath(base, this.mounted)
    }

    canUpgrade(e: EntitySnapshot) {
        return this.available.vehicles.length > 0 && !!this.closeup(vehiclePath(e))
    }

    warmCar(e: EntitySnapshot, distance: number) {
        if (!this.started || this.detailRequests || (this.warm && distance >= this.warm.distance)) return
        const path = this.closeup(vehiclePath(e))
        if (path && !this.requested.has(path)) this.warm = { path, distance }
    }

    // A failed optional upgrade must not hide the standard vehicle.
    private preferred(base: string, detailed: boolean) {
        const high = detailed && this.closeup(base)
        if (!high || (this.requested.has(high) && !this.loading.has(high) && !this.templates.has(high)))
            return base
        return high
    }

    // Resolve the ego and followed car before any background LOD requests.
    // Request the selected quality directly, without first downloading another mesh.
    pinCar(e: EntitySnapshot | undefined, detailed: boolean) {
        const files = this.available.vehicles
        if (!e || !files.length || !e.kind.endsWith('Vehicle') || poweredStyle(e)) return
        const base = vehiclePath(e)
        const path = this.preferred(base, detailed)
        if (!this.requested.has(path)) this.enqueue(path, 'vehicles')
        this.pinned.set(e.id, path)
    }
    private run = ''
    begin(run = '', useCarla = false) {
        // Keep people, bikes and loaded templates alive across fleet changes.
        // The collision vignette needs hinged doors from approach to replay.
        const vehicles = this.available.vehicles
        if (vehicles === defaults.vehicles || vehicles === carlaCars) {
            const next = useCarla && run !== doorScene ? carlaCars : defaults.vehicles
            if (vehicles !== next) {
                this.available.vehicles = next
                useFleet.setState({ vehicles: next })
            }
        }
        // Entity IDs are local to a run. Keep shared assets, but never reuse
        // another run's occupant, skeleton or vehicle while a new mesh streams in.
        if (run !== this.run) {
            for (const [id, item] of this.instances) this.remove(id, item)
            this.run = run
        }
        this.fleet?.begin()
        this.buildBudget = 3
        this.warm = undefined
        this.pinned.clear()
        for (const item of this.instances.values()) item.root.visible = false
    }
    show(
        e: EntitySnapshot,
        pose: Object3D,
        travel: number,
        steering: number,
        time: number,
        distanceSq: number,
        lowBeam: boolean,
        blink: boolean,
        nearEgo: boolean,
        focus: boolean,
        carReach: number,
        retainDetail: boolean,
    ) {
        const style = poweredStyle(e)
        const human = e.kind === 'Pedestrian',
            bike = e.kind === 'Cyclist' || !!style
        const category = human ? 'pedestrians' : bike ? 'two_wheelers' : 'vehicles'
        const files = this.available[category]
        let item = this.instances.get(e.id)
        const pinned = this.pinned.get(e.id)
        let key = pinned
        if (style) {
            if (distanceSq > (item ? 155 : 135) ** 2) return false
            // The chassis is instanced. Only the seated rig needs a scene graph.
            key = style
            if (!this.templates.has(key))
                this.templates.set(key, {
                    scene: new Group(),
                    size: new Vector3(1, 1, 1),
                    offset: new Vector3(),
                    angle: 0,
                    clips: [],
                    materials: new ActorMaterials(),
                    bike: frames[style].fit,
                })
        } else if (!key) {
            // Decode small bundled models ahead of the visible range on a free zoom.
            const distance = (human ? 120 : bike ? 135 : carReach) + (item ? 20 : 0)
            if (!files.length || distanceSq > (distance + 100) ** 2) return false
            const base = human
                ? files[walkerIndex(e.id, files.length)]
                : bike
                  ? files[(e.id - 1) % files.length]
                  : vehiclePath(e)
            const visible = distanceSq <= distance ** 2
            if (!visible && !packaged(base)) return false
            if (!this.requested.has(base)) this.enqueue(base, category)
            // NearbyCars applies the quality budget. Reuse the previous rig on
            // its first frame back while the next visible set is being ranked.
            const closeup = focus || (retainDetail && item && (this.dormant.has(e.id) || distanceSq < 45 ** 2))
                ? this.closeup(base) : undefined
            if (focus && closeup && !this.requested.has(closeup))
                this.enqueue(closeup, 'vehicles')
            if (!visible) return false
            key = closeup && (focus || item?.root.name === closeup) && this.templates.has(closeup)
                ? closeup : base
        }
        const people = this.available.pedestrians
        const close = pinned || bike || nearEgo || distanceSq < (item?.hasRider ? 65 : 50) ** 2
        const passenger =
            human || !close || !people.length ? undefined : people[walkerIndex(e.id, people.length)]
        if (passenger && !this.requested.has(passenger)) this.enqueue(passenger, 'pedestrians')
        // Keep the distant bicycle and its rider together until both are ready.
        if (bike && passenger && this.loading.has(passenger)) return false
        const ready = this.templates.get(key)
        const template = ((pinned || this.buildBudget > 0) && ready) || item?.template
        if (!template) return false
        if (
            item &&
            (item.template !== template ||
                item.headsign !== e.headsign ||
                item.backpack !== e.backpack)
        ) {
            this.remove(e.id, item)
            item = undefined
        }
        if (!item) {
            const start = performance.now()
            item = instance(template, e, this.detail)
            if (human && e.backpack && packaged(key))
                this.backpacks.attach(item.body, key, e.backpack, e.id)
            this.instances.set(e.id, item)
            this.group.add(item.root)
            item.root.name = key
            item.root.traverse((o) => {
                o.userData.actor = e.id
            })
            this.buildBudget -= performance.now() - start
        }
        const { root, wheels, walk, lamps } = item
        item.repaint?.(e.kind === 'EgoVehicle' ? useFleet.getState().paint : undefined)
        lamps?.(e, lowBeam, blink)
        item.doors?.(e.doors)
        item.shadow?.(e.doors, steering, distanceSq)
        root.visible = true
        root.position.copy(pose.position)
        root.quaternion.copy(pose.quaternion)
        const size = template.size
        if (human) root.scale.setScalar(e.height / size.y)
        else if ('Rectangle' in e.footprint) {
            const { length, width } = e.footprint.Rectangle
            if (style) root.scale.setScalar(1)
            else if (bike) root.scale.setScalar(Math.min(length / size.x, 1.065 / size.y))
            else root.scale.set(length / size.x, e.height / size.y, width / size.z)
        }
        if (!human) {
            const occupant = passenger ? this.templates.get(passenger) : undefined
            const creating = occupant && !item.hasRider
            if (!creating || this.buildBudget > 0) {
                const start = creating ? performance.now() : 0
                item.hasRider = item.occupy(occupant, travel, e.speed)
                if (!bike && demo) item.stepOut(occupant, this.run)
                if (creating) this.buildBudget -= performance.now() - start
            }
        }
        for (const w of wheels) {
            w.node.quaternion
                .copy(w.rest)
                .multiply(spin.setFromAxisAngle(w.axis, -travel / (w.radius * root.scale.y)))
            if (w.front && !bike)
                w.node.quaternion.premultiply(spin.setFromAxisAngle(w.up, steering))
        }
        const pedal = item.pedal
        if (pedal) {
            pedal.node.quaternion
                .copy(pedal.rest)
                .multiply(spin.setFromAxisAngle(pedal.axis, (-travel * 2 * Math.PI) / 3.7))
            spin.invert()
            for (const { node, rest } of pedal.platforms) node.quaternion.copy(spin).multiply(rest)
        }
        item.detail(distanceSq)
        walk?.update(Math.abs(e.speed), travel, time, root.scale.y)
        return true
    }
    private remove(id: number, item: Instance) {
        item.resetDriver()
        item.walk?.mixer.stopAllAction()
        item.walk?.mixer.uncacheRoot(item.body)
        release(item.root, true)
        this.group.remove(item.root)
        this.instances.delete(id)
        this.dormant.delete(id)
    }
    livery(e: EntitySnapshot) {
        if (!e.vehicle_model) return
        return this.templates.get(vehiclePath(e))?.livery
    }
    silhouette(e: EntitySnapshot, pose: Object3D) {
        if (!this.fleet || !this.available.vehicles.length) return false
        const path = vehiclePath(e)
        if (this.folder?.files.has(path) || this.mounted.has(path)) return false
        return this.fleet.show(path, e, pose)
    }
    end(hiddenCar?: number) {
        this.fleet?.end()
        // At most one speculative detail decode. Pedestrians and ordinary
        // meshes have separate queues and do not block an approaching car.
        if (this.warm && !this.detailRequests && !this.requested.has(this.warm.path))
            this.enqueue(this.warm.path, 'vehicles', true)
        const now = performance.now()
        for (const [id, item] of this.instances) {
            if (item.root.visible) {
                this.dormant.delete(id)
                if (id === hiddenCar) item.root.visible = false
                continue
            }
            // Keep only a small number of vehicle rigs through brief camera
            // pans. Hidden rigs receive no pose work and issue no draw calls.
            if (item.template.fixtures) {
                const until = this.dormant.get(id)
                if (until !== undefined && now < until) continue
                if (until === undefined && this.dormant.size < 16) {
                    this.dormant.set(id, now + 2000)
                    continue
                }
            }
            this.remove(id, item)
        }
        return hiddenCar === undefined ? undefined : this.instances.get(hiddenCar)?.root
    }
    dispose() {
        if (this.abort.signal.aborted) return
        this.abort.abort()
        if (useFleet.getState().vehicles === this.available.vehicles)
            useFleet.setState({ vehicles: [], detail: undefined })
        if (--decoderUsers === 0) {
            decoder?.useWorkers(0)
            decoder = undefined
        }
        this.progress?.finish()
        // Give visible vehicles precedence when the complete catalogue
        // cannot fit in the idle cache.
        for (const [id, item] of this.instances) {
            const path = item.root.name
            const lease = this.shared.get(path)
            if (lease && item.root.visible) {
                this.shared.delete(path)
                this.shared.set(path, lease)
            }
            this.remove(id, item)
        }
        if (this.fleet) release(this.fleet.group)
        this.parking.dispose()
        this.reductions.dispose()
        this.detail.dispose()
        for (const [path, model] of this.templates) {
            if (!this.shared.has(path)) disposeTemplate(model)
        }
        this.templates.clear()
        for (const lease of this.shared.values()) lease.release()
        this.shared.clear()
        this.backpacks.dispose()
    }
}
