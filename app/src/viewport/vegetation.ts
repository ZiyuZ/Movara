import { BufferGeometry, Float32BufferAttribute, Vector3 } from 'three'
import {
    cameraPosition,
    positionGeometry,
    positionLocal,
    positionWorld,
    smoothstep,
    uniform,
    vec3,
    uv,
    normalWorld,
    materialColor,
} from 'three/tsl'
import { sequence } from './textures'
import { snowCover } from './weather'

export const windBearing = 103
const bearing = (windBearing * Math.PI) / 180
const windAxis = vec3(Math.sin(bearing), 0, -Math.cos(bearing))
export const breeze = uniform(0),
    plantTime = uniform(0),
    sunlight = uniform(new Vector3()),
    leafLight = uniform(0)

// Instancing has already transformed positionLocal to street metres.
// Bend the branch and the base of its leaf card together. Only tips flutter.
export function sway(kind: 'leaf' | 'wood' | 'shrub' | 'grass') {
    const p = positionLocal
    const t = plantTime
    const phase = p.dot(windAxis).mul(0.63).sub(t.mul(2.6))
    const gust = phase.sin().add(phase.mul(0.43).add(p.z.mul(0.57)).sin().mul(0.58))
    const tree = kind === 'leaf' || kind === 'wood'
    const height = tree
        ? positionGeometry.y.saturate().pow(2)
        : kind === 'grass'
          ? positionGeometry.y.mul(6)
          : positionGeometry.y.add(0.55)
    const bend = gust
        .mul(0.42)
        .add(0.55)
        .mul(tree ? 0.31 : 0.07)
    const flutter =
        kind === 'leaf'
            ? p.z.mul(4.7).add(p.x.mul(2)).add(t.mul(10)).sin().mul(uv().y).mul(0.052)
            : 0
    return p.add(windAxis.mul(bend.add(flutter).mul(height).mul(breeze)))
}

// Thin leaves scatter light forward, strongest when looking towards the sun.
const through = positionWorld.sub(cameraPosition).normalize().dot(sunlight).saturate()
export const transmission = materialColor.rgb
    .mul(vec3(1.22, 1.08, 0.62))
    .mul(through.pow(5).mul(0.94).add(0.095))
    .mul(normalWorld.dot(sunlight).abs().mul(0.65).add(0.35))
    .mul(leafLight)
    .mul(snowCover.oneMinus())

// One shared tuft patch per reserved bed. Geometry y is in metres. The
// normalized XZ plane is scaled to each plot by its instance matrix.
export function grassPatch() {
    const rnd = sequence(2731),
        points: number[] = [],
        colors: number[] = [],
        normals: number[] = []
    for (let i = 0; i < 115; i++) {
        const x = rnd() * 0.88 - 0.44,
            z = rnd() * 0.83 - 0.415
        const size = 0.062 + rnd() * 0.13
        for (let j = 0; j < 4; j++) {
            const a = rnd() * Math.PI * 2,
                c = Math.cos(a),
                s = Math.sin(a)
            const w = 0.003 + rnd() * 0.003,
                h = size * (0.65 + rnd() * 0.42)
            const tint = 0.74 + rnd() * 0.36
            points.push(
                x - c * w,
                0,
                z - s * w,
                x + s * 0.021,
                h,
                z - c * 0.037,
                x + c * w,
                0,
                z + s * w,
            )
            colors.push(0.25, 0.34, 0.23, 1.46 * tint, 1.39 * tint, 0.91 * tint, 0.31, 0.43, 0.25)
            for (let k = 0; k < 3; k++) normals.push(s, 0.75, -c)
        }
    }
    const g = new BufferGeometry()
    for (const [name, data] of [
        ['position', points],
        ['normal', normals],
        ['color', colors],
    ] as const)
        g.setAttribute(name, new Float32BufferAttribute(data, 3))
    return g
}
export const bladePosition = sway('grass').sub(
    vec3(0, positionGeometry.y.mul(smoothstep(17, 38, positionLocal.distance(cameraPosition))), 0),
)
