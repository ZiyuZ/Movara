import { MeshStandardNodeMaterial } from 'three/webgpu'
import {
    positionWorld,
    cameraPosition,
    normalWorld,
    equirectUV,
    mix,
    smoothstep,
    attribute,
    normalGeometry,
    vec2,
    uv,
    texture,
    materialEmissive,
    varying,
} from 'three/tsl'
import { type Ref, useLayoutEffect, useMemo, useRef } from 'react'
import { extend, useFrame } from '@react-three/fiber'
import {
    Color,
    InstancedMesh,
    PointLight,
    Vector3,
    MathUtils,
    DoubleSide,
    FrontSide,
    type Texture,
} from 'three'
import { twilight } from './streetscape'
import { usePreferences } from '@/store/preferences'
import { frameBuffer } from '@/store/frameBuffer'
import type { cityLayout } from './cityLayout'
import { crownGeometry, foliage, bark } from './foliage'
import { canvas, sequence, tile, skyline } from './textures'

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
            ctx.fillStyle = 'rgba(12,27,42,' + (0.08 + rnd() * 0.52) + ')'
            ctx.fillRect(x + a, y + b, w, h)
            if (rnd() < 0.34) {
                lit.fillStyle = rnd() > 0.5 ? '#ffce88' : '#ffe2ad'
                lit.globalAlpha = 0.35 + rnd() * 0.65
                lit.fillRect(x + a, y + b, w, h)
                lit.globalAlpha = 1
            }
            if (rnd() < 0.39) {
                const height = rnd() * h * 0.9
                ctx.fillStyle = 'rgba(208,211,204,.4)'
                ctx.fillRect(x + a, y + b, w, height)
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

type Batches = ReturnType<typeof cityLayout>['batches']
function Block({
    kind,
    items,
    material,
    panorama,
}: {
    kind: keyof Batches
    items: Batches[keyof Batches]
    panorama: Texture
    material?: Ref<MeshStandardNodeMaterial>
}) {
    const mesh = useRef<InstancedMesh>(null)
    const canopy = kind === 'leaf'
    const surface = useMemo(
        () => (canopy ? foliage() : kind === 'wood' ? bark() : undefined),
        [kind, canopy],
    )
    const crown = useMemo(() => (kind === 'leaf' ? crownGeometry() : undefined), [kind])
    useLayoutEffect(
        () => () => {
            surface?.dispose()
            crown?.dispose()
        },
        [surface, crown],
    )
    const maps = useMemo(
        () => (kind === 'glass' || kind === 'stone' ? facade(kind === 'glass') : null),
        [kind],
    )
    const windows = useMemo(() => {
        if (!maps) return
        const data = new Float32Array(items.length * 4)
        items.forEach(({ matrix }, i) => {
            const m = matrix.elements
            data.set(
                [
                    Math.round(Math.hypot(m[0], m[1], m[2]) / 3),
                    Math.round(Math.hypot(m[8], m[9], m[10]) / 3),
                    Math.round(Math.hypot(m[4], m[5], m[6]) / 3.4),
                    i % 64,
                ],
                i * 4,
            )
        })
        const size = attribute('facade', 'vec4')
        const span = normalGeometry.x.abs().greaterThan(0.5).select(size.y, size.x)
        const offset = vec2(size.w.mod(8), size.w.div(8).floor())
        const coords = varying(uv().mul(vec2(span, size.z).max(1)).add(offset).mul(0.125))
        // Exclude sills, frames, mullions and transoms from the glass.
        const curtain = kind === 'glass'
        const pane = coords.mul(8).fract().mul(128)
        const u = pane.x.sub(64).abs(),
            v = pane.y
                .negate()
                .add(128)
                .sub(curtain ? 7 : 19)
        const height = curtain ? 103 : 77
        const glass = smoothstep(1, 3, u)
            .mul(smoothstep(curtain ? 59 : 48, curtain ? 61 : 50, u).oneMinus())
            .mul(smoothstep(4, 6, v))
            .mul(smoothstep(height - 2, height, v).oneMinus())
            .mul(smoothstep(0, 2, v.sub(height * 0.26 + 1).abs()))
        const incident = positionWorld.sub(cameraPosition).normalize()
        const ray = incident.reflect(normalWorld)
        const reflected = texture(panorama, equirectUV(ray)).rgb
        const fresnel = incident.dot(normalWorld).abs().oneMinus().pow(3)
        return {
            data,
            color: mix(
                texture(maps.map, coords).rgb,
                reflected,
                glass.mul(fresnel.mul(0.28).add(0.56)),
            ),
            roughness: mix(0.83, 0.24, glass),
            emission: texture(maps.emissiveMap, coords)
                .rgb.mul(materialEmissive)
                .mul(normalGeometry.y.abs().oneMinus()),
        }
    }, [items, maps, kind, panorama])
    useLayoutEffect(
        () => () => {
            maps?.map.dispose()
            maps?.emissiveMap.dispose()
        },
        [maps],
    )
    useLayoutEffect(() => {
        const m = mesh.current!,
            tint = new Color()
        items.forEach(({ matrix, color }, i) => {
            m.setMatrixAt(i, matrix)
            m.setColorAt(i, tint.set(color))
        })
        m.instanceMatrix.needsUpdate = true
        if (m.instanceColor) m.instanceColor.needsUpdate = true
        m.computeBoundingSphere()
    }, [items])
    return (
        <instancedMesh
            name={'city-' + kind}
            ref={mesh}
            args={[undefined, undefined, items.length]}
            castShadow
            receiveShadow
        >
            {crown ? (
                <primitive object={crown} attach="geometry" />
            ) : kind === 'pot' ? (
                <cylinderGeometry args={[0.5, 0.37, 1, 16]} />
            ) : kind === 'wood' || kind === 'pole' ? (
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
                ref={material}
                map={surface}
                side={canopy ? DoubleSide : FrontSide}
                alphaTest={canopy ? 0.33 : 0}
                vertexColors={canopy}
                colorNode={windows?.color}
                emissiveNode={windows?.emission}
                roughness={0.84}
                roughnessNode={windows?.roughness}
                metalness={kind === 'glass' ? 0.26 : kind === 'pole' ? 0.55 : 0.04}
                emissive={maps ? 'white' : kind === 'light' ? '#ffe4ad' : 'black'}
                emissiveIntensity={0}
            />
        </instancedMesh>
    )
}
export function CityEnvironment({ batches, active }: { batches: Batches; active: boolean }) {
    const panorama = useMemo(skyline, [])
    useLayoutEffect(() => () => panorama.dispose(), [panorama])
    const glass = useRef<MeshStandardNodeMaterial>(null)
    const stone = useRef<MeshStandardNodeMaterial>(null)
    const light = useRef<MeshStandardNodeMaterial>(null)
    // Baked road illumination covers the entire city. A small, fixed pool
    // also lights moving cars and tree crowns immediately around the camera.
    const posts = useMemo(
        () => batches.light.map(({ matrix }) => new Vector3().setFromMatrixPosition(matrix)),
        [batches],
    )
    const nearby = useMemo(
        () => [new PointLight(0xffdaa0, 0, 17), new PointLight(0xffdaa0, 0, 17)],
        [],
    )
    const focus = useMemo(() => new Vector3(), [])
    const materials: Partial<Record<keyof Batches, Ref<MeshStandardNodeMaterial>>> = {
        glass,
        stone,
        light,
    }
    useFrame(({ camera }) => {
        if (!active) return
        const elevation = frameBuffer.latest()?.snapshot.environment.sun_elevation_deg ?? 42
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
        a.intensity = darkness * 42 * (1 - MathUtils.smoothstep(first, 60, 280))
        b.intensity = darkness * 42 * (1 - MathUtils.smoothstep(second, 60, 280))
        const windows = usePreferences.getState().windows
        const lit = windows === 'auto' ? darkness : Number(windows === 'on')
        if (glass.current) glass.current.emissiveIntensity = lit * 1.12
        if (stone.current) stone.current.emissiveIntensity = lit * 1.12
        if (light.current) light.current.emissiveIntensity = darkness * 9
    })
    return (
        <>
            {nearby.map((lamp) => (
                <primitive key={lamp.uuid} object={lamp} />
            ))}
            {(Object.keys(batches) as (keyof Batches)[]).map(
                (kind) =>
                    batches[kind].length > 0 && (
                        <Block
                            panorama={panorama}
                            key={kind}
                            kind={kind}
                            items={batches[kind]}
                            material={materials[kind]}
                        />
                    ),
            )}
        </>
    )
}
