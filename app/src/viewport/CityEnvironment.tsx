import { type Ref, useLayoutEffect, useMemo, useRef } from 'react'
import { useFrame } from '@react-three/fiber'
import { Color, InstancedMesh, MathUtils, MeshStandardMaterial } from 'three'
import { frameBuffer } from '@/store/frameBuffer'
import type { Layers, MapProps } from './RoadNetworkMesh'
import { cityLayout } from './cityLayout'
import { canvas, foliage, sequence, tile } from './textures'

function facade(curtain: boolean) {
    const ctx = canvas(1024),
        lit = canvas(1024),
        rnd = sequence(curtain ? 17 : 31)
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
                lit.globalAlpha = 0.55 + rnd() * 0.45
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

type Batches = ReturnType<typeof cityLayout>
function Block({
    kind,
    items,
    material,
}: {
    kind: keyof Batches
    items: Batches[keyof Batches]
    material?: Ref<MeshStandardMaterial>
}) {
    const mesh = useRef<InstancedMesh>(null)
    const canopy = useMemo(() => (kind === 'leaf' ? foliage() : undefined), [kind])
    useLayoutEffect(() => () => canopy?.dispose(), [canopy])
    const maps = useMemo(
        () => (kind === 'glass' || kind === 'stone' ? facade(kind === 'glass') : null),
        [kind],
    )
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
            {kind === 'leaf' ? (
                <icosahedronGeometry args={[0.5, 1]} />
            ) : kind === 'wood' || kind === 'pole' ? (
                <cylinderGeometry args={[0.37, 0.55, 1, 8]} />
            ) : (
                <boxGeometry />
            )}
            <meshStandardMaterial
                ref={material}
                map={canopy}
                bumpMap={canopy}
                bumpScale={0.025}
                {...maps}
                roughness={maps ? 0.47 : 0.84}
                metalness={kind === 'glass' ? 0.26 : kind === 'pole' ? 0.55 : 0.04}
                emissive={maps ? 'white' : kind === 'light' ? '#ffe4ad' : 'black'}
                emissiveIntensity={0}
                onBeforeCompile={(shader) => {
                    if (!maps) return
                    shader.vertexShader = shader.vertexShader.replace(
                        '#include <uv_vertex>',
                        `#include <uv_vertex>
            vec2 scale=vec2(abs(normal.x)>.5?length(instanceMatrix[2].xyz):length(instanceMatrix[0].xyz),length(instanceMatrix[1].xyz));
            vec2 offset=floor(fract(instanceMatrix[3].xz*vec2(.71,.89))*8.);
            vMapUv=(uv*round(scale/vec2(3.,3.4))+offset)*.125;
            vEmissiveMapUv=vMapUv;`,
                    )
                }}
            />
        </instancedMesh>
    )
}
export function CityEnvironment({
    view,
    center,
    layers,
    active,
}: MapProps & Layers & { active: boolean }) {
    const batches = useMemo(() => cityLayout({ view, center, layers }), [view, center, layers])
    const glass = useRef<MeshStandardMaterial>(null)
    const stone = useRef<MeshStandardMaterial>(null)
    const light = useRef<MeshStandardMaterial>(null)
    const materials: Partial<Record<keyof Batches, Ref<MeshStandardMaterial>>> = {
        glass,
        stone,
        light,
    }
    useFrame(() => {
        if (!active) return
        const elevation = frameBuffer.latest()?.snapshot.environment.sun_elevation_deg ?? 42
        const darkness = 1 - MathUtils.smoothstep(elevation, -6, 14)
        if (glass.current) glass.current.emissiveIntensity = darkness * 1.27
        if (stone.current) stone.current.emissiveIntensity = darkness * 1.27
        if (light.current) light.current.emissiveIntensity = darkness * 6
    })
    return (Object.keys(batches) as (keyof Batches)[]).map(
        (kind) =>
            batches[kind].length > 0 && (
                <Block key={kind} kind={kind} items={batches[kind]} material={materials[kind]} />
            ),
    )
}
