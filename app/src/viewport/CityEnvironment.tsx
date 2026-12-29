import type { Scans, useStreetAssets } from './streetAssets'
import { MeshStandardNodeMaterial } from 'three/webgpu'
import {
    positionWorld,
    cameraPosition,
    instanceIndex,
    normalWorld,
    normalView,
    fwidth,
    mix,
    smoothstep,
    attribute,
    normalGeometry,
    vec2,
    vec3,
    normalMap,
    uv,
    texture,
    materialEmissive,
    varying,
} from 'three/tsl'
import { Fragment, type Ref, useLayoutEffect, useMemo, useRef } from 'react'
import { extend, useFrame } from '@react-three/fiber'
import {
    InstancedBufferAttribute,
    InstancedMesh,
    PointLight,
    Vector3,
    MathUtils,
    DoubleSide,
    FrontSide,
} from 'three'
import { twilight } from './streetscape'
import { usePreferences } from '@/store/preferences'
import { grassPatch, bladePosition, sway, transmission } from './vegetation'
import { useCamera } from '@/store/camera'
import { sky, leafColor, snowCover } from './weather'
import type { cityLayout } from './cityLayout'
import { crownGeometry, foliage, bark } from './foliage'
import { distantTree, treeLevel } from './treeDistance'
import type { StreetVisibility } from './streetVisibility'
import { treeShadows } from './treeShadows'
import { canvas, sequence, tile } from './textures'

const grassTint = mix(vec3(1), vec3(2.2, 2.1, 3.2), snowCover)
const shrubPosition = sway('shrub')
const plantPosition = { leaf: sway('leaf'), wood: sway('wood') }
const Standard = extend(MeshStandardNodeMaterial)
function facade(curtain: boolean) {
    const ctx = canvas(1024),
        lit = canvas(1024),
        rnd = sequence(curtain ? 17 : 31)
    lit.fillStyle = 'black'
    lit.fillRect(0, 0, 1024, 1024)
    ctx.fillStyle = curtain ? '#536674' : '#ddd9d2'
    ctx.fillRect(0, 0, 1024, 1024)
    for (let j = 0; j < 8; j++)
        for (let i = 0; i < 8; i++) {
            const x = i * 128,
                y = j * 128
            ctx.fillStyle = curtain ? '#687a86' : '#d6d1c6'
            ctx.fillRect(x, y, 128, 128)
            ctx.fillStyle = curtain ? '#84959e' : '#bcbdb9'
            ctx.fillRect(x, y, 128, 3)
            ctx.fillStyle = '#eff1ed'
            ctx.fillRect(x, y + 3, 127, 2)
            const a = curtain ? 3 : 14,
                b = curtain ? 7 : 19,
                w = 128 - 2 * a,
                h = curtain ? 103 : 77
            ctx.fillStyle = '#303e47'
            ctx.fillRect(x + a - 2, y + b - 2, w + 4, h + 4)
            const gradient = ctx.createLinearGradient(x, y, x, y + 128)
            gradient.addColorStop(0, '#a4c1ce')
            gradient.addColorStop(0.64, '#668093')
            gradient.addColorStop(1, '#374959')
            ctx.fillStyle = gradient
            ctx.fillRect(x + a, y + b, w, h)
            ctx.fillStyle = 'rgba(12,27,42,' + (0.03 + rnd() * 0.42) + ')'
            ctx.fillRect(x + a, y + b, w, h)
            if (!curtain) {
                // Recess shadows, runoff under sills, and cladding joints.
                const shadow = ctx.createLinearGradient(x, y + b + h, x, y + 127)
                shadow.addColorStop(0, 'rgba(42,36,27,.48)')
                shadow.addColorStop(1, 'rgba(42,36,27,0)')
                ctx.fillStyle = shadow
                ctx.fillRect(x + a - 1, y + b + h, w + 2, 128 - b - h)
                ctx.fillStyle = 'rgba(42,37,30,.28)'
                ctx.fillRect(x, y, 1.5, 128)
                for (let k = 0; k < 11; k++)
                    ctx.fillRect(x + a + rnd() * w, y + b + h, 0.6, rnd() * 17)
            }
            if (rnd() < 0.42) {
                lit.fillStyle = ['#ffca84', '#f7debd', '#b4cde0', '#ffd7a5'][Math.floor(rnd() * 4)]
                lit.globalAlpha = 0.35 + rnd() * 0.65
                lit.fillRect(x + a, y + b, w, h)
                lit.globalAlpha = 1
            }
            // Furnish each bay in the two atlases so silhouettes survive
            // after dark. Mipmaps filter the slats and frames at distance.
            const desk = y + b + h * (0.73 + rnd() * 0.16)
            const offset = x + a + 9 + rnd() * (w - 44)
            for (const c of [ctx, lit]) {
                c.fillStyle = 'rgba(8,16,25,.55)'
                c.fillRect(x + a, desk, w, y + b + h - desk)
                c.fillRect(offset, desk - 12, 20, 11)
                c.fillRect(offset + 8, desk - 3, 3, 4)
                c.fillStyle = 'rgba(26,28,31,.36)'
                c.fillRect(x + a + 6, y + b, 4, h)
                c.fillRect(x + a + w - 10, y + b, 4, h)
            }
            if (rnd() < 0.55) {
                const height = rnd() * h * 0.9
                ctx.fillStyle = 'rgba(208,211,204,.4)'
                ctx.fillRect(x + a, y + b, w, height)
                ctx.fillStyle = 'rgba(25,27,31,.28)'
                for (let k = 3; k < height; k += 4) ctx.fillRect(x + a, y + b + k, w, 1)
                lit.fillStyle = 'rgba(0,0,0,.5)'
                lit.fillRect(x + a, y + b, w, height)
            }
            for (const c of [ctx, lit]) {
                c.fillStyle = c === ctx ? '#31424b' : 'black'
                c.fillRect(x + 63, y + b, 3, h)
                c.fillRect(x + a, y + b + h * 0.26, w, 2)
                c.fillRect(x + a, y + b, w, 5)
            }
            ctx.fillStyle = '#f0f1eb'
            ctx.fillRect(x + a - 3, y + b + h + 2, w + 6, 3)
        }
    return { map: tile(ctx), emissiveMap: tile(lit) }
}

// One sign atlas per category. Side and rear faces keep the backing colour.
function signage(kind: 'transit' | 'shop') {
    const ctx = canvas(1024)
    const transit = kind === 'transit'
    const names = transit
        ? ['CITY BUS    12', 'CITY BUS    07', 'CITY BUS    32', 'CITY BUS    16']
        : ['A T E L I E R', 'C O F F E E', 'M A R K E T', 'B O O K S']
    ctx.textAlign = 'center'
    ctx.textBaseline = 'middle'
    names.forEach((text, i) => {
        ctx.fillStyle = transit ? '#16436a' : ['#413f3a', '#614636', '#304940', '#293644'][i]
        ctx.fillRect(0, i * 256, 1024, 256)
        ctx.fillStyle = transit ? '#f7fbff' : '#f6e5be'
        ctx.font = 'bold 116px sans-serif'
        ctx.fillText(text, 512, i * 256 + 132)
        if (transit) {
            ctx.fillStyle = '#efbc4c'
            ctx.fillRect(32, i * 256 + 26, 18, 204)
        }
    })
    return tile(ctx)
}
type Batches = ReturnType<typeof cityLayout>['batches']
function Block({
    kind,
    items,
    material,
    wall,
}: {
    kind: keyof Batches
    items: Batches[keyof Batches]
    wall?: Scans['wall']
    material?: Ref<MeshStandardNodeMaterial>
}) {
    const mesh = useRef<InstancedMesh>(null)
    const grass = kind === 'grass'
    const canopy = kind === 'leaf' || kind === 'crown'
    const sign = useMemo(
        () => (kind === 'transit' || kind === 'shop' ? signage(kind) : null),
        [kind],
    )
    const signColor = useMemo(() => {
        if (!sign) return
        const coords = vec2(uv().x, uv().y.add(instanceIndex.mod(4).toFloat()).mul(0.25))
        return normalGeometry.z
            .lessThan(-0.5)
            .select(texture(sign, varying(coords)).rgb, vec3(0.055))
    }, [sign])
    useLayoutEffect(() => () => sign?.dispose(), [sign])
    const surface = useMemo(
        () => (canopy ? foliage() : kind === 'wood' ? bark() : undefined),
        [kind, canopy],
    )
    const crown = useMemo(
        () => (grass ? grassPatch() : canopy ? crownGeometry() : undefined),
        [canopy, grass],
    )
    useLayoutEffect(
        () => () => {
            surface?.dispose()
            crown?.dispose()
        },
        [surface, crown],
    )
    const maps = useMemo(
        () =>
            kind === 'glass' || kind === 'stone' || kind === 'skyline'
                ? facade(kind === 'glass')
                : null,
        [kind],
    )
    const windows = useMemo(() => {
        if (!maps) return
        const data = new Float32Array(items.length * 4)
        for (let i = 0; i < items.length; i++) {
            const m = items.matrices.subarray(i * 16, i * 16 + 16)
            data.set(
                [
                    Math.round(Math.hypot(m[0], m[1], m[2]) / 3),
                    Math.round(Math.hypot(m[8], m[9], m[10]) / 3),
                    Math.round(Math.hypot(m[4], m[5], m[6]) / 3.4),
                    i % 64,
                ],
                i * 4,
            )
        }
        const size = attribute('facade', 'vec4')
        const span = normalGeometry.x.abs().greaterThan(0.5).select(size.y, size.x)
        const offset = vec2(size.w.mod(8), size.w.div(8).floor())
        const coords = varying(uv().mul(vec2(span, size.z).max(1)).add(offset).mul(0.125))
        if (kind === 'skyline')
            return {
                data,
                metalness: undefined,
                color: texture(maps.map, coords).rgb,
                emission: texture(maps.emissiveMap, coords)
                    .rgb.mul(materialEmissive)
                    .mul(normalGeometry.y.abs().oneMinus()),
            }
        // Exclude sills, frames, mullions and transoms from the glass.
        const curtain = kind === 'glass'
        const pane = coords.mul(8).fract().mul(128)
        const footprint = fwidth(coords).mul(8)
        const detail = smoothstep(0.025, 0.19, footprint.x.max(footprint.y)).oneMinus()
        const u = pane.x.sub(64).abs(),
            v = pane.y
                .negate()
                .add(128)
                .sub(curtain ? 7 : 19)
        const height = curtain ? 103 : 77
        const paneMask = smoothstep(1, 3, u)
            .mul(smoothstep(curtain ? 59 : 48, curtain ? 61 : 50, u).oneMinus())
            .mul(smoothstep(4, 6, v))
            .mul(smoothstep(height - 2, height, v).oneMinus())
            .mul(smoothstep(0, 2, v.sub(height * 0.26 + 1).abs()))
        const glass = mix(curtain ? 0.67 : 0.42, paneMask, detail).mul(
            normalGeometry.y.abs().oneMinus(),
        )
        const incident = positionWorld.sub(cameraPosition).normalize()
        // Window-local ray to the first exit plane of a unit room. The tangent
        // follows BoxGeometry's U direction on each of the four vertical faces.
        const origin = vec3(pane.div(128), 0)
        const dir = vec3(
            incident.dot(vec3(0, 1, 0).cross(normalWorld)),
            incident.y,
            incident.dot(normalWorld).abs().mul(0.68),
        )
        const distances = dir
            .greaterThan(0)
            .select(vec3(1), vec3(0))
            .sub(origin)
            .abs()
            .div(dir.abs().max(0.0001))
        const hit = origin.add(dir.mul(distances.x.min(distances.y).min(distances.z)))
        const ceiling = smoothstep(0.98, 1, hit.y)
        const floor = smoothstep(0, 0.02, hit.y).oneMinus()
        const back = smoothstep(0.98, 1, hit.z)
        const partition = smoothstep(0.012, 0.03, hit.x.sub(0.35).abs())
            .mul(back)
            .add(back.oneMinus())
        const lightPanel = smoothstep(0.12, 0.17, hit.x.sub(0.5).abs()).oneMinus().mul(ceiling)
        const room = back
            .mul(0.28)
            .add(0.46)
            .add(ceiling.mul(0.46))
            .add(lightPanel.mul(0.7))
            .sub(floor.mul(0.31))
            .mul(partition.mul(0.65).add(0.35))
            .mul(hit.z.mul(-0.23).add(1))
        const facade = texture(maps.map, coords).rgb
        const masonry = wall
            ? facade.mul(texture(wall.diffuse, coords.mul(5)).rgb.mul(1.15).add(0.59))
            : facade
        const inside = wall ? facade.mul(mix(0.77, room, detail)) : facade
        const wallUv = coords.mul(5)
        return {
            data,
            normal: wall
                ? mix(
                      normalMap(texture(wall.normal, wallUv), vec2(0.35)),
                      normalView,
                      glass,
                  ).normalize()
                : undefined,
            color: mix(masonry, inside.mul(1.42), glass),
            metalness: mix(0.035, curtain ? 0.32 : 0.21, glass),
            roughness: mix(
                wall ? texture(wall.rough, wallUv).r.mul(0.4).add(0.5) : 0.83,
                0.18,
                glass,
            ),
            emission: texture(maps.emissiveMap, coords)
                .rgb.mul(materialEmissive)
                .mul(wall ? mix(0.8, room, detail) : 1)
                .mul(normalGeometry.y.abs().oneMinus()),
        }
    }, [items, maps, kind, wall])
    useLayoutEffect(
        () => () => {
            maps?.map.dispose()
            maps?.emissiveMap.dispose()
        },
        [maps],
    )
    useLayoutEffect(() => {
        const m = mesh.current!
        m.instanceMatrix.array.set(items.matrices)
        m.instanceColor = new InstancedBufferAttribute(items.colors, 3)
        m.instanceMatrix.needsUpdate = true
        if (m.instanceColor) m.instanceColor.needsUpdate = true
        m.computeBoundingSphere()
    }, [items])
    return (
        <instancedMesh
            name={'city-' + kind}
            ref={mesh}
            args={[undefined, undefined, items.length]}
            castShadow={!grass && kind !== 'screen' && kind !== 'skyline'}
            receiveShadow={kind !== 'skyline'}
        >
            {crown ? (
                <primitive object={crown} attach="geometry" />
            ) : kind === 'pot' ? (
                <cylinderGeometry args={[0.5, 0.37, 1, 16]} />
            ) : kind === 'wood' || kind === 'pole' || kind === 'proxyPole' ? (
                <cylinderGeometry args={[0.37, 0.55, 1, kind === 'wood' ? 5 : 8]} />
            ) : (
                <boxGeometry>
                    {windows && (
                        <instancedBufferAttribute
                            attach="attributes-facade"
                            args={[windows.data, 4]}
                        />
                    )}
                </boxGeometry>
            )}
            <Standard
                key={wall?.diffuse.uuid}
                normalNode={windows?.normal}
                ref={material}
                map={surface}
                positionNode={grass ? bladePosition : canopy ? shrubPosition : undefined}
                side={canopy || grass ? DoubleSide : FrontSide}
                alphaToCoverage={canopy}
                alphaTest={canopy ? 0.2 : 0}
                vertexColors={canopy || grass}
                colorNode={
                    grass
                        ? grassTint
                        : canopy && surface
                          ? leafColor(surface)
                          : (signColor ?? windows?.color)
                }
                transparent={kind === 'screen'}
                opacity={kind === 'screen' ? 0.28 : 1}
                depthWrite={kind !== 'screen'}
                emissiveNode={canopy ? transmission : (signColor?.mul(0.39) ?? windows?.emission)}
                roughness={kind === 'screen' ? 0.18 : 0.84}
                roughnessNode={windows?.roughness}
                metalnessNode={windows?.metalness}
                metalness={kind === 'glass' ? 0.26 : kind === 'pole' ? 0.55 : 0.04}
                emissive={maps ? 'white' : kind === 'light' ? '#ffe4ad' : 'black'}
                emissiveIntensity={0}
            />
        </instancedMesh>
    )
}
type Stands = ReturnType<typeof cityLayout>['trees']
function TreeStand({
    views,
    tree,
    stand,
    large,
}: {
    tree: NonNullable<ReturnType<typeof useStreetAssets>['trees']>[number]
    stand: Stands[number]
    large: boolean
    views?: StreetVisibility
}) {
    const leaves = useRef<InstancedMesh[]>([])
    const branches = useRef<InstancedMesh[]>([])
    const proxy = usePreferences(
        (s) => large && (s.lighting === 'high' || s.lighting === 'balanced'),
    )
    const shadows = useRef<ReturnType<typeof treeShadows> | undefined>(undefined)
    const levels = useMemo(() => {
        const levels = [
            { leaves: tree.leaf.geometry, trunk: tree.wood.geometry },
            { leaves: tree.far, trunk: tree.trunk },
        ]
        if (large) levels.push(distantTree(tree.far), distantTree(tree.far, 14))
        return levels
    }, [tree, large])
    const last = useMemo(() => new Vector3(Infinity, 0, 0), [stand])
    const sight = useMemo(
        () => ({ forward: new Vector3(), last: new Vector3(), point: new Vector3(), reach: 0, rear: false }),
        [stand],
    )
    const split = useMemo(() => new Uint8Array(stand.length), [stand])
    const map = tree.leaf.map
    const tint = useMemo(() => leafColor(map), [map])
    useLayoutEffect(() => {
        for (let i = 0; i < levels.length; i++) {
            const mesh = leaves.current[i]
            const wood = branches.current[i]
            mesh.count = wood.count = 0
            mesh.instanceColor = new InstancedBufferAttribute(stand.colors.slice(), 3)
            wood.instanceMatrix = mesh.instanceMatrix
        }
        last.x = Infinity
        if (proxy) shadows.current = treeShadows(leaves.current, branches.current)
        return () => {
            shadows.current?.dispose()
            shadows.current = undefined
            for (const level of levels.slice(2)) {
                level.trunk.dispose()
                level.leaves.dispose()
            }
        }
    }, [stand, last, levels, proxy])
    useFrame(({ camera }) => {
        if (!useCamera.getState().street) return
        // Leave the near field intact for offscreen shadow casters. Beyond
        // it, cull against a cone wider than the screen diagonal so mirrors,
        // moving crowns and turns don't reveal the edge of a packed stand.
        const proj = camera.projectionMatrix.elements
        const reach =
            large && proj[15] === 0 ? 1 / Math.hypot(1, 1 / proj[0], 1 / proj[5]) - 0.13 : -1
        if (large) camera.getWorldDirection(sight.forward)
        if (
            last.distanceToSquared(camera.position) < 4 && sight.rear === !!views?.rearActive &&
            (!large ||
                (sight.last.distanceToSquared(sight.forward) < 0.002 && sight.reach === reach))
        )
            return
        sight.rear = !!views?.rearActive
        sight.last.copy(sight.forward)
        sight.reach = reach
        const first = !Number.isFinite(last.x)
        last.copy(camera.position)
        const m = stand.matrices
        let changed = first
        for (let i = 0; i < stand.length; i++) {
            const k = i * 16 + 12
            const x = m[k] - last.x,
                y = m[k + 1] + 5 - last.y,
                z = m[k + 2] - last.z
            const distance = x * x + y * y + z * z
            const f = sight.forward
            const hidden = distance > 210 ** 2 && reach > 0 &&
                (views?.revision
                    ? !views.sees(sight.point.set(x,y,z).add(last), 18 + 0.07 * Math.sqrt(distance))
                    : x * f.x + y * f.y + z * f.z < reach * Math.sqrt(distance))
            const lod = hidden ? 255 : treeLevel(distance, split[i], large)
            if (lod !== split[i]) {
                changed = true
                split[i] = lod
            }
        }
        if (!changed) return
        for (let i = 0; i < levels.length; i++) leaves.current[i].count = 0
        for (let i = 0; i < stand.length; i++) {
            if (split[i] === 255) continue
            const mesh = leaves.current[split[i]]
            mesh.instanceMatrix.array.set(m.subarray(i * 16, i * 16 + 16), mesh.count * 16)
            mesh.instanceColor!.array.set(stand.colors.subarray(i * 3, i * 3 + 3), mesh.count * 3)
            mesh.count++
        }
        for (let i = 0; i < levels.length; i++) {
            const mesh = leaves.current[i]
            const wood = branches.current[i]
            mesh.visible = wood.visible = mesh.count > 0
            wood.count = mesh.count
            if (!mesh.count) continue
            mesh.computeBoundingSphere()
            wood.computeBoundingSphere()
            for (const attr of [mesh.instanceColor!, mesh.instanceMatrix]) {
                attr.clearUpdateRanges()
                attr.addUpdateRange(0, mesh.count * attr.itemSize)
                attr.needsUpdate = true
            }
        }
        shadows.current?.update()
    })
    return levels.map(({ leaves: geometry, trunk }, i) => (
        <Fragment key={geometry.uuid}>
            <instancedMesh
                ref={(mesh) => {
                    if (mesh) branches.current[i] = mesh
                }}
                name="tree-wood"
                args={[trunk, undefined, stand.length]}
                castShadow={!proxy && i < 2}
                receiveShadow
            >
                <Standard
                    map={tree.wood.map}
                    color="#b49a80"
                    roughness={0.89}
                    positionNode={i ? undefined : plantPosition.wood}
                />
            </instancedMesh>
            <instancedMesh
                ref={(mesh) => {
                    if (mesh) leaves.current[i] = mesh
                }}
                name="tree-leaves"
                args={[geometry, undefined, stand.length]}
                castShadow={!proxy && i < 2}
                receiveShadow
            >
                <Standard
                    colorNode={tint}
                    map={map}
                    side={DoubleSide}
                    alphaToCoverage
                    alphaTest={i ? 0.18 : 0.28}
                    roughness={0.89}
                    positionNode={i ? undefined : plantPosition.leaf}
                    emissiveNode={transmission}
                />
            </instancedMesh>
        </Fragment>
    ))
}

export function Trees({
    views,
    trees,
    sites,
    large = false,
}: {
    trees: NonNullable<ReturnType<typeof useStreetAssets>['trees']>
    sites: ReturnType<typeof cityLayout>['trees']
    large?: boolean
    views?: StreetVisibility
}) {
    return trees.map(
        (tree, i) =>
            sites[i].length > 0 && (
                <TreeStand
                    views={views}
                    key={tree.wood.geometry.uuid}
                    tree={tree}
                    stand={sites[i]}
                    large={large}
                />
            ),
    )
}
export function CityEnvironment({
    kit,
    layout,
    stage,
    trees,
    wall,
    active,
}: {
    stage: number
    kit?: ReturnType<typeof useStreetAssets>['kit']
    layout: ReturnType<typeof cityLayout>
    trees: ReturnType<typeof useStreetAssets>['trees']
    wall?: Scans['wall']
    active: boolean
}) {
    const { batches } = layout
    const horizon = useRef<MeshStandardNodeMaterial>(null)
    const glass = useRef<MeshStandardNodeMaterial>(null)
    const stone = useRef<MeshStandardNodeMaterial>(null)
    const light = useRef<MeshStandardNodeMaterial>(null)
    // Baked road illumination covers the entire city. A small, fixed pool
    // also lights moving cars and tree crowns immediately around the camera.
    const posts = useMemo(
        () =>
            Array.from({ length: batches.light.length }, (_, i) =>
                new Vector3().fromArray(batches.light.matrices, i * 16 + 12),
            ),
        [batches],
    )
    const nearby = useMemo(
        () => [new PointLight(0xffdaa0, 0, 17), new PointLight(0xffdaa0, 0, 17)],
        [],
    )
    const focus = useMemo(() => new Vector3(), [])
    const materials: Partial<Record<keyof Batches, Ref<MeshStandardNodeMaterial>>> = {
        skyline: horizon,
        glass,
        stone,
        light,
    }
    useFrame(({ camera }) => {
        if (!active) return
        const elevation = sky.sun_elevation_deg ?? 42
        const darkness = twilight(elevation)
        camera.getWorldDirection(focus).multiplyScalar(7).add(camera.position)
        let first = Infinity,
            second = Infinity
        const [a, b] = nearby
        if (darkness > 0)
            for (const post of posts) {
                const d = focus.distanceToSquared(post)
                if (d >= second) continue
                if (d < first) {
                    second = first
                    b.position.copy(a.position)
                    first = d
                    a.position.copy(post)
                } else {
                    second = d
                    b.position.copy(post)
                }
            }
        a.intensity = darkness * 65 * (1 - MathUtils.smoothstep(first, 60, 280))
        b.intensity = darkness * 65 * (1 - MathUtils.smoothstep(second, 60, 280))
        const windows = usePreferences.getState().windows
        const lit = windows === 'auto' ? darkness : Number(windows === 'on')
        if (horizon.current) horizon.current.emissiveIntensity = lit * 0.36
        if (glass.current) glass.current.emissiveIntensity = lit * 1.12
        if (stone.current) stone.current.emissiveIntensity = lit * 1.12
        if (light.current) light.current.emissiveIntensity = darkness * 9
    })
    return (
        <>
            {nearby.map((lamp) => (
                <primitive key={lamp.uuid} object={lamp} />
            ))}
            {stage >= 3 && trees && <Trees trees={trees} sites={layout.trees} />}
            {(Object.keys(batches) as (keyof Batches)[]).map((kind) => {
                const items = batches[kind]
                if (!items.length) return null
                if (kind === 'seat' || kind === 'hydrant' || kind === 'utility') {
                    if (!kit || stage < 4) return null
                    const model = kit[kind]
                    return (
                        <instancedMesh
                            key={kind}
                            name={'street-' + kind}
                            castShadow
                            receiveShadow
                            args={[model.geometry, model.material, items.length]}
                            onUpdate={(mesh) => {
                                mesh.instanceMatrix.array.set(items.matrices)
                                mesh.instanceMatrix.needsUpdate = true
                                mesh.computeBoundingSphere()
                            }}
                        />
                    )
                }
                if (kit && (kind === 'proxy' || kind === 'proxyPole')) return null
                return (
                    (stage >= 4 || ['glass', 'stone', 'skyline'].includes(kind)) &&
                    !(trees && (kind === 'wood' || kind === 'crown')) && (
                        <Block
                            wall={wall}
                            key={kind}
                            kind={kind}
                            items={items}
                            material={materials[kind]}
                        />
                    )
                )
            })}
        </>
    )
}
