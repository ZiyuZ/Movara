import { useMemo, useRef, useLayoutEffect } from 'react'
import { extend, useThree, useFrame } from '@react-three/fiber'
import { MeshBasicNodeMaterial, RenderPipeline, WebGPURenderer } from 'three/webgpu'
import { uniform, positionGeometry, mix, smoothstep, pass, vec4 } from 'three/tsl'
import { bloom } from 'three/addons/tsl/display/BloomNode.js'
import { fbm } from './terrain'
import {
    BackSide,
    type PerspectiveCamera,
    Color,
    DataTexture,
    EquirectangularReflectionMapping,
    DirectionalLight,
    Fog,
    HemisphereLight,
    MathUtils,
    Object3D,
    Vector3,
} from 'three'
import { Precipitation } from './Precipitation'
import { frameBuffer } from '@/store/frameBuffer'

const gold = new Color('#ffab5b'),
    white = new Color('#fff9ed'),
    moon = new Color('#779cde'),
    evening = new Color('#ffab70'),
    night = new Color('#243359'),
    overcast = new Color('#afbfcb')
const clearSky = new Color('#6194c3'),
    horizon = new Color('#e5eef3'),
    upper = new Color('#76a6dc')
// A small, local sky probe gives glass a horizon reflection without an HDR download.
function skyProbe() {
    const pixels = new Uint8Array(128 * 64 * 4)
    const color = new Color()
    for (let y = 0; y < 64; y++) {
        if (y < 32) color.set('#56605c')
        else color.set('#e4f0fc').lerp(upper, (y - 32) / 32)
        for (let x = 0; x < 128; x++)
            pixels.set([color.r * 255, color.g * 255, color.b * 255, 255], (128 * y + x) * 4)
    }
    const texture = new DataTexture(pixels, 128, 64)
    texture.mapping = EquirectangularReflectionMapping
    texture.needsUpdate = true
    return texture
}
const Basic = extend(MeshBasicNodeMaterial)
function skyNodes() {
    const cover = uniform(0),
        solar = uniform(new Vector3()),
        sunColor = uniform(new Color()),
        zenith = uniform(new Color()),
        horizon = uniform(new Color())
    const dir = positionGeometry.normalize()
    const d = dir.dot(solar).saturate(),
        h = dir.y.max(0)
    const sky = mix(zenith, horizon, h.mul(-4.4).exp())
    const noise = fbm(dir.xz.mul(2.2).div(h.add(0.06)))
    const layer = smoothstep(0.22, 0.57, noise.add(cover.mul(0.79)))
        .mul(smoothstep(0, 0.09, h))
        .mul(smoothstep(0, 0.14, cover))
    const clouds = horizon.mul(cover.mul(-0.43).add(1.23)).add(sunColor.mul(0.15).mul(d))
    const halo = sunColor.mul(d.pow(18).mul(0.34).add(d.pow(3100))).mul(layer.oneMinus())
    return { cover, solar, sunColor, zenith, horizon, colorNode: mix(sky, clouds, layer).add(halo) }
}

// A positive frame priority owns presentation, including direct map draws while the street sleeps.
function StreetPipeline({
    active,
    perspective,
}: {
    active: boolean
    perspective: PerspectiveCamera
}) {
    const gl = useThree((s) => s.gl),
        scene = useThree((s) => s.scene)
    const pipeline = useRef<RenderPipeline | null>(null)
    useLayoutEffect(() => {
        if (!(gl instanceof WebGPURenderer)) throw new Error('Missing WebGPU renderer')
        const base = pass(scene, perspective)
        const hdr = base.getTextureNode()
        // Reject invalid HDR samples before they spread into the bloom pyramid.
        const safe = hdr.rgb
            .length()
            .lessThan(65000)
            .select(hdr, vec4(0, 0, 0, 1))
        const glow = bloom(safe, 0.47, 0.36, 1.9)
        glow.smoothWidth.value = 0.15
        const render = new RenderPipeline(gl, safe.add(glow))
        pipeline.current = render
        return () => {
            pipeline.current = null
            render.dispose()
            glow.dispose()
            base.dispose()
        }
    }, [gl, scene, perspective])
    useFrame(({ camera }) => {
        if (active && camera === perspective && pipeline.current) pipeline.current.render()
        else gl.render(scene, camera)
    }, 1)
    return null
}

export function SceneAtmosphere({
    active,
    camera: perspective,
}: {
    active: boolean
    camera: PerspectiveCamera
}) {
    const environment = useMemo(skyProbe, [])
    useLayoutEffect(() => () => environment.dispose(), [environment])
    const sun = useRef<DirectionalLight>(null)
    const sky = useRef<HemisphereLight>(null)
    const scene = useThree((s) => s.scene)
    const mist = useMemo(() => new Fog('#d9e5ec', 50, 1000), [])
    useLayoutEffect(() => {
        if (!active) return
        scene.environment = environment
        scene.fog = mist
        return () => {
            scene.environment = null
            scene.fog = null
        }
    }, [active, scene, environment, mist])
    const dome = useRef<Object3D>(null)
    const uniforms = useMemo(skyNodes, [])
    const target = useMemo(() => new Object3D(), [])
    const forward = useMemo(() => new Vector3(), [])
    useFrame(({ camera }) => {
        if (!active) return
        const light = sun.current,
            fill = sky.current,
            fog = mist
        if (!light || !fill) return
        const env = frameBuffer.latest()?.snapshot.environment
        const alt = MathUtils.degToRad(env?.sun_elevation_deg ?? 56)
        const az = MathUtils.degToRad(env?.sun_azimuth_deg ?? 35)
        const cloud = env?.cloud_cover ?? 0.15
        uniforms.cover.value = cloud
        const day = MathUtils.smoothstep(alt, -0.17, 0.2)
        const warmth = 1 - MathUtils.smoothstep(alt, 0.025, 0.66)
        const noon = Math.max(0, Math.sin(alt))
        const overhead = -camera.getWorldDirection(forward).y
        const range = overhead > 0.25 ? Math.max(0, camera.position.y / overhead) : 0
        target.position.copy(camera.position).addScaledVector(forward, range || 26)
        target.position.y = 0
        uniforms.solar.value.set(
            Math.cos(alt) * Math.cos(az),
            Math.sin(alt),
            -Math.cos(alt) * Math.sin(az),
        )
        light.position.copy(uniforms.solar.value).multiplyScalar(210).add(target.position)
        light.color.copy(white).lerp(gold, warmth)
        light.intensity =
            alt <= 0
                ? 0
                : (1.02 + 2.36 * noon) * (1 - cloud * 0.9) * MathUtils.smoothstep(alt, 0, 0.08)
        light.shadow.radius = 0.65 + cloud * 2.2
        fill.color
            .copy(moon)
            .lerp(horizon, day)
            .lerp(evening, day * warmth * 0.35)
        fill.intensity = 0.36 + day * (0.44 + noon * 0.62 + cloud * 1.24)
        scene.environmentIntensity = 0.04 + day * (0.22 + noon * 0.23)
        fog.near = env?.fog_start_m ?? 0
        fog.far = Math.max(fog.near + 1, env?.fog_visibility_m ?? 2000)
        uniforms.horizon.value
            .copy(horizon)
            .lerp(evening, warmth)
            .lerp(overcast, cloud)
            .lerp(night, 1 - day)
        uniforms.zenith.value
            .copy(clearSky)
            .lerp(overcast, cloud)
            .lerp(night, 1 - day)
            .multiplyScalar(0.38 + day * 0.62)
        uniforms.sunColor.value.copy(light.color).multiplyScalar(day * (1 - cloud) * 0.8)
        fog.color.copy(uniforms.horizon.value)
        dome.current?.position.copy(camera.position)
    })
    return (
        <>
            <group visible={active}>
                <Precipitation />
                <mesh ref={dome} renderOrder={-2}>
                    <sphereGeometry args={[8000, 32, 16]} />
                    <Basic
                        colorNode={uniforms.colorNode}
                        side={BackSide}
                        depthWrite={false}
                        fog={false}
                    />
                </mesh>
                <hemisphereLight ref={sky} args={['#e4f3ff', '#a7ac96', 2]} />
                <primitive object={target} />
                <directionalLight
                    ref={sun}
                    color="#fff1da"
                    target={target}
                    castShadow
                    shadow-mapSize-width={2048}
                    shadow-mapSize-height={2048}
                    shadow-camera-left={-64}
                    shadow-camera-right={64}
                    shadow-camera-top={64}
                    shadow-camera-bottom={-64}
                    shadow-camera-near={1}
                    shadow-camera-far={450}
                    shadow-normalBias={0.025}
                    shadow-bias={-0.00012}
                />
            </group>
            <StreetPipeline active={active} perspective={perspective} />
        </>
    )
}
