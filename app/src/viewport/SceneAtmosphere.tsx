import { useMemo, useRef, useLayoutEffect } from 'react'
import { useFrame } from '@react-three/fiber'
import { Bloom, EffectComposer } from '@react-three/postprocessing'
import {
    BackSide,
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
import { frameBuffer } from '@/store/frameBuffer'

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
export function SceneAtmosphere() {
    const environment = useMemo(skyProbe, [])
    useLayoutEffect(() => () => environment.dispose(), [environment])
    const sun = useRef<DirectionalLight>(null)
    const sky = useRef<HemisphereLight>(null)
    const mist = useRef<Fog>(null)
    const dome = useRef<Object3D>(null)
    const { target, forward, uniforms } = useMemo(
        () => ({
            target: new Object3D(),
            forward: new Vector3(),
            uniforms: {
                zenith: { value: new Color('#6596c0') },
                horizon: { value: new Color('#e5eef3') },
            },
        }),
        [],
    )
    useFrame(({ camera, scene }) => {
        const light = sun.current,
            fill = sky.current,
            fog = mist.current
        if (!light || !fill || !fog) return
        const env = frameBuffer.latest()?.snapshot.environment
        const alt = MathUtils.degToRad(env?.sun_elevation_deg ?? 56)
        const az = MathUtils.degToRad(env?.sun_azimuth_deg ?? 35)
        const cloud = env?.cloud_cover ?? 0.15
        const day = Math.max(0, Math.sin(alt))
        const overhead = -camera.getWorldDirection(forward).y
        const range = overhead > 0.25 ? Math.max(0, camera.position.y / overhead) : 0
        target.position.copy(camera.position).addScaledVector(forward, range || 26)
        target.position.y = 0
        light.position
            .set(Math.cos(alt) * Math.cos(az), Math.max(0.12, day), -Math.cos(alt) * Math.sin(az))
            .multiplyScalar(210)
            .add(target.position)
        light.intensity = day * (1 - cloud * 0.78) * 2.45
        fill.intensity = 0.62 + day * 1.22 + cloud * 0.36
        scene.environmentIntensity = 0.09 + day * 0.31
        fog.near = range + (env?.fog_start_m ?? 0)
        fog.far = fog.near + Math.max(8, Math.min(1000, env?.fog_visibility_m ?? 1000))
        uniforms.horizon.value.copy(horizon).multiplyScalar(0.22 + day * 0.88)
        uniforms.zenith.value
            .copy(clearSky)
            .lerp(uniforms.horizon.value, cloud * 0.7)
            .multiplyScalar(0.2 + day)
        fog.color.copy(uniforms.horizon.value)
        dome.current?.position.copy(camera.position)
    })
    return (
        <>
            <primitive attach="environment" object={environment} />
            <fog attach="fog" args={['#d9e5ec', 50, 1000]} ref={mist} />
            <mesh ref={dome} renderOrder={-2}>
                <sphereGeometry args={[8000, 32, 16]} />
                <shaderMaterial
                    side={BackSide}
                    depthWrite={false}
                    uniforms={uniforms}
                    vertexShader="varying float altitude; void main(){altitude=normalize(position).y;gl_Position=projectionMatrix*modelViewMatrix*vec4(position,1.);}"
                    fragmentShader="varying float altitude; uniform vec3 horizon; uniform vec3 zenith; void main(){gl_FragColor=vec4(mix(horizon,zenith,smoothstep(-.05,.53,altitude)),1.);}"
                />
            </mesh>
            <hemisphereLight ref={sky} args={['#e4f3ff', '#a7ac96', 2]} />
            <primitive object={target} />
            <directionalLight
                ref={sun}
                color="#fff1da"
                target={target}
                castShadow
                shadow-mapSize-width={1024}
                shadow-mapSize-height={1024}
                shadow-camera-left={-85}
                shadow-camera-right={85}
                shadow-camera-top={85}
                shadow-camera-bottom={-85}
                shadow-camera-near={1}
                shadow-camera-far={450}
                shadow-normalBias={0.025}
                shadow-bias={-0.00012}
            />
            <EffectComposer multisampling={4}>
                <Bloom
                    luminanceThreshold={1.08}
                    luminanceSmoothing={0.15}
                    intensity={0.47}
                    mipmapBlur
                    radius={0.36}
                />
            </EffectComposer>
        </>
    )
}
