import { frameBuffer } from '@/store/frameBuffer'
import { useTheme } from '@/store/theme'
import { useCamera } from '@/store/camera'
import { streetTextures } from './textures'
import { useRef, useEffect, useMemo } from 'react'
import { useFrame } from '@react-three/fiber'
import { DoubleSide, type Vector3, type MeshStandardMaterial, Color, MathUtils } from 'three'
import type { NetworkView } from '@/generated'
import type { surfaces } from './surfaces'

export type MapProps = { view: NetworkView; center: Vector3 }
export type Layers = { layers: ReturnType<typeof surfaces> }
const snow = new Color(0.62, 0.68, 0.75)
const landscape = new Color('#798b80'),
    map = new Color('#1d262e'),
    day = new Color('#a5b69d'),
    paper = new Color('#edf1f3')
export function RoadNetworkMesh({ view, center, layers }: MapProps & Layers) {
    const { lawn, stone } = useMemo(streetTextures, [])
    useEffect(
        () => () => {
            lawn.dispose()
            stone.dispose()
        },
        [lawn, stone],
    )
    const dark = useTheme((s) => s.theme === 'dark')
    const pavement = useRef<MeshStandardMaterial>(null)
    const water = useRef({ value: 0 })
    const frost = useRef({ value: 0 })
    const terrain = useRef<MeshStandardMaterial>(null)
    useFrame(({ camera }) => {
        if (!useCamera.getState().street) return
        const env = frameBuffer.latest()?.snapshot.environment
        const mat = pavement.current
        if (mat) {
            const wet = env?.road_wetness ?? 0
            water.current.value = env?.puddle_cover ?? 0
            mat.roughness = 0.94 - 0.69 * wet
            mat.envMapIntensity = 0.36 + wet * 1.38 + water.current.value
            mat.color.setScalar(1 - wet * 0.46)
            frost.current.value = env?.snow_cover ?? 0
        }
        terrain.current?.color
            .lerpColors(
                dark ? landscape : day,
                dark ? map : paper,
                useCamera.getState().projection === '3d'
                    ? 0
                    : MathUtils.smoothstep(camera.position.y, 145, 280),
            )
            .lerp(snow, frost.current.value * 0.87)
    })
    return (
        <>
            {/* The landscape is a backdrop. It never competes with the road in the depth buffer. */}
            <mesh
                renderOrder={-1}
                rotation={[-Math.PI / 2, 0, 0]}
                position-y={view.bounds_min.z - center.y - 0.24}
                receiveShadow
            >
                <planeGeometry args={[12000, 12000]} />
                <meshStandardMaterial ref={terrain} map={lawn} roughness={1} depthWrite={false} />
            </mesh>
            {layers.map(({ positions, colors }, i) => (
                <mesh key={i} receiveShadow renderOrder={i}>
                    <bufferGeometry onUpdate={(g) => g.computeVertexNormals()}>
                        <bufferAttribute attach="attributes-position" args={[positions, 3]} />
                        <bufferAttribute attach="attributes-color" args={[colors, 3]} />
                    </bufferGeometry>
                    <meshStandardMaterial
                        ref={i === 0 ? pavement : undefined}
                        onBeforeCompile={
                            i === 0
                                ? (shader) => {
                                      shader.uniforms.grain = { value: stone }
                                      shader.uniforms.cover = water.current
                                      shader.uniforms.frost = frost.current
                                      shader.vertexShader =
                                          'varying vec2 groundXZ;\n' +
                                          shader.vertexShader.replace(
                                              '#include <begin_vertex>',
                                              '#include <begin_vertex>\ngroundXZ=position.xz;',
                                          )
                                      shader.fragmentShader =
                                          'varying vec2 groundXZ; uniform sampler2D grain; uniform float cover,frost;\n' +
                                          shader.fragmentShader.replace(
                                              '#include <roughnessmap_fragment>',
                                              `#include <roughnessmap_fragment>
                            vec3 sampleGrain=texture2D(grain,groundXZ*.25).rgb;
                            float grit=(vColor.r>.24?sampleGrain.g:sampleGrain.r)-.5;
                            diffuseColor.rgb*=1.+grit*(vColor.r>.24?1.45:1.1);
                            roughnessFactor=clamp(roughnessFactor+(sampleGrain.b-.5)*.23,.08,1.);
                            diffuseColor.rgb=mix(diffuseColor.rgb,vec3(.56,.63,.72),frost*(vColor.r<.1?.64:.88));
                            float pool=0.;
                            if(cover>0. && vColor.r<.1){
                                vec2 p=groundXZ;
                                p+=vec2(sin(p.y*.45),cos(p.x*.67))*.86;
                                float h=.5+.16*sin(p.x*1.35+sin(p.y*1.6))+.15*sin(p.y*2.3+p.x*.32)+.11*cos(p.x*3.6-p.y*4.3)+.06*sin(p.y*8.7+p.x*7.2);
                                float w=max(.045,fwidth(h));
                                pool=smoothstep(h-w,h+w,cover);
                                roughnessFactor=mix(roughnessFactor,.08,pool);
                                diffuseColor.rgb*=1.-pool*.32;
                                // A low-angle sheen from the sky probe is strongest over pooled water.
                                float grazing=1.-clamp(abs(dot(normalize(vNormal),normalize(vViewPosition))),0.,1.);
                                diffuseColor.rgb+=vec3(.105,.14,.18)*pool*grazing*grazing;
                            }`,
                                          )
                                      shader.fragmentShader = shader.fragmentShader.replace(
                                          '#include <normal_fragment_maps>',
                                          `#include <normal_fragment_maps>
                                      vec3 dx=dFdx(vViewPosition),dy=dFdy(vViewPosition);
                                      vec3 s=cross(dy,normal),t=cross(normal,dx);
                                      float det=dot(dx,s);
                                      vec3 bump=sign(det)*(dFdx(grit)*s+dFdy(grit)*t);
                                      normal=normalize(normal+bump*.005*(1.-pool)*(1.-frost)/max(1e-6,abs(det)));`,
                                      )
                                  }
                                : undefined
                        }
                        vertexColors
                        roughness={i ? 0.95 : 0.94}
                        side={DoubleSide}
                        polygonOffset={!!i}
                        polygonOffsetFactor={-2}
                        polygonOffsetUnits={-3}
                    />
                </mesh>
            ))}
        </>
    )
}
