import { useMemo, useSyncExternalStore, useRef } from 'react'
import { DoubleSide, type ShaderMaterial } from 'three'
import { useFrame } from '@react-three/fiber'
import { useCamera } from '@/store/camera'
import { frameBuffer } from '@/store/frameBuffer'
import { sampleForRender } from './pose'

function kind() {
    const p = frameBuffer.latest()?.snapshot.environment.precipitation
    if (!p || p === 'None') return null
    if ('Rain' in p && p.Rain.intensity > 0) return 'rain'
    if ('Snow' in p && p.Snow.intensity > 0) return 'snow'
    return null
}
export function Precipitation() {
    const active = useSyncExternalStore(frameBuffer.subscribe, kind)
    return active ? <Particles snow={active === 'snow'} /> : null
}

// Deterministic GPU particles in a camera-local wrapping volume. Simulation time also freezes on pause.
function Particles({ snow }: { snow: boolean }) {
    const material = useRef<ShaderMaterial>(null)
    const initial = useMemo(
        () => ({
            time: { value: 0 },
            wind: { value: 0 },
            amount: { value: 0 },
            snow: { value: snow ? 1 : 0 },
        }),
        [snow],
    )
    useFrame(({ clock }) => {
        if (!useCamera.getState().street || !material.current) return
        const uniforms = material.current.uniforms
        const s = sampleForRender(clock.elapsedTime)
        const env = s?.to.snapshot.environment
        const p = env?.precipitation
        uniforms.amount.value =
            !p || p === 'None'
                ? 0
                : 'Rain' in p
                  ? p.Rain.intensity
                  : 'Snow' in p
                    ? p.Snow.intensity
                    : 0
        uniforms.wind.value = env?.wind_intensity ?? 0
        if (s) uniforms.time.value = s.from.sim_time + (s.to.sim_time - s.from.sim_time) * s.alpha
    })
    return (
        <instancedMesh
            args={[undefined, undefined, 7200]}
            frustumCulled={false}
            raycast={() => {}}
            renderOrder={6}
        >
            <planeGeometry />
            <shaderMaterial
                side={DoubleSide}
                forceSinglePass
                transparent
                depthWrite={false}
                ref={material}
                uniforms={initial}
                vertexShader={`
            uniform float time,wind,amount,snow;
            varying vec2 coord;
            varying float fade;
            vec3 hash(float n){
                vec3 p=fract(n*vec3(.1031,.1030,.0973));
                p+=dot(p,p.yzx+33.33);
                return fract((p.xxy+p.yzz)*p.zyx);
            }
            void main(){
                float id=float(gl_InstanceID);
                vec3 r=hash(id+1.);
                vec3 space=vec3(36.,22.,36.);
                vec3 velocity=vec3(wind*6.,-mix(16.,1.65,snow),wind*1.4);
                vec3 p=space*r+velocity*time*(.85+r.x*.3);
                p.x+=snow*sin(time*1.2+r.y*58.)*.38;
                vec3 offset=mod(p-cameraPosition+space*.5,space)-space*.5;
                vec4 eye=viewMatrix*vec4(cameraPosition+offset,1.);
                coord=uv*2.-1.;
                float depth=-eye.z;
                fade=smoothstep(.6,2.,depth)*(1.-smoothstep(10.,18.,length(offset)))*step(id+.5,7200.*amount);
                float radius=mix(.008,.024,snow)*(1.+.05*max(depth,0.));
                eye.xy+=coord*radius;
                eye.xy-=coord.y*(mat3(viewMatrix)*velocity).xy*.014*(1.-snow);
                gl_Position=projectionMatrix*eye;
            }`}
                fragmentShader={`
            varying vec2 coord; varying float fade; uniform float snow;
            void main(){
                float a=(1.-smoothstep(.12,1.,dot(coord,coord)))*fade;
                gl_FragColor=vec4(mix(vec3(.68,.81,.94),vec3(1.),snow),a*mix(.52,.95,snow));
            }`}
            />
        </instancedMesh>
    )
}
