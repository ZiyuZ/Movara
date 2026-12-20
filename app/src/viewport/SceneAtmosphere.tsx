import { useMemo, useRef, useLayoutEffect } from 'react'
import { useFrame } from '@react-three/fiber'
import { Bloom, EffectComposer } from '@react-three/postprocessing'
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
    type ShaderMaterial,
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
    const mist = useRef<Fog>(null)
    const dome = useRef<Object3D>(null)
    const skyMaterial = useRef<ShaderMaterial>(null)
    const { target, forward, uniforms } = useMemo(
        () => ({
            target: new Object3D(),
            forward: new Vector3(),
            uniforms: {
                cover: { value: 0 },
                solar: { value: new Vector3() },
                sunColor: { value: new Color() },
                zenith: { value: new Color('#6596c0') },
                horizon: { value: new Color('#e5eef3') },
            },
        }),
        [],
    )
    useFrame(({ camera, scene }) => {
        if (!active) return
        const light = sun.current,
            fill = sky.current,
            fog = mist.current
        if (!light || !fill || !fog || !skyMaterial.current) return
        const env = frameBuffer.latest()?.snapshot.environment
        const alt = MathUtils.degToRad(env?.sun_elevation_deg ?? 56)
        const az = MathUtils.degToRad(env?.sun_azimuth_deg ?? 35)
        const cloud = env?.cloud_cover ?? 0.15
        // R3F copies scalar uniforms into the material when the shader mounts.
        skyMaterial.current.uniforms.cover.value = cloud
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
            {active && (
                <>
                    <primitive attach="environment" object={environment} />
                    <fog attach="fog" args={['#d9e5ec', 50, 1000]} ref={mist} />
                </>
            )}
            <group visible={active}>
                <Precipitation />
                <mesh ref={dome} renderOrder={-2}>
                    <sphereGeometry args={[8000, 32, 16]} />
                    <shaderMaterial
                        ref={skyMaterial}
                        side={BackSide}
                        depthWrite={false}
                        uniforms={uniforms}
                        vertexShader="varying vec3 ray; void main(){ray=position;gl_Position=projectionMatrix*modelViewMatrix*vec4(position,1.);}"
                        fragmentShader={`varying vec3 ray; uniform vec3 horizon,zenith,solar,sunColor;
                    uniform float cover;
                    float hash(vec2 p){
                        vec3 q=fract(p.xyx*vec3(.1031,.11369,.13787));
                        q+=dot(q,q.yzx+19.19);
                        return fract((q.x+q.y)*q.z);
                    }
                    float noise(vec2 p){
                        vec2 a=floor(p), f=fract(p);
                        f=f*f*(3.-2.*f);
                        return mix(mix(hash(a),hash(a+vec2(1,0)),f.x),mix(hash(a+vec2(0,1)),hash(a+1.),f.x),f.y);
                    }
                    void main(){
                        vec3 dir=normalize(ray);
                        float d=max(dot(dir,solar),0.);
                        float h=max(0.,dir.y);
                        vec3 sky=mix(zenith,horizon,exp(-4.4*h));
                        float layer=0.;
                        if(cover>0. && h>0.){
                            vec2 p=dir.xz*2.2/(h+.06);
                            float n=.52*noise(p)+.28*noise(p*2.13)+.14*noise(p*4.4)+.06*noise(p*9.1);
                            layer=smoothstep(.72-.59*cover,.98-.59*cover,n)*smoothstep(0.,.09,h)*smoothstep(0.,.14,cover);
                            sky=mix(sky,horizon*(1.23-.43*cover)+sunColor*.15*d,layer);
                        }
                        gl_FragColor=vec4(sky+sunColor*(.34*pow(d,18.)+pow(d,3100.))*(1.-layer),1.);
                    }`}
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
            <EffectComposer camera={perspective} enabled={active} multisampling={4}>
                <Bloom
                    luminanceThreshold={1.9}
                    luminanceSmoothing={0.15}
                    intensity={0.47}
                    mipmapBlur
                    radius={0.36}
                />
            </EffectComposer>
        </>
    )
}
