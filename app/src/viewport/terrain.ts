import type { Texture } from 'three'
import type { Node } from 'three/webgpu'
import {
    attribute,
    materialColor,
    mix,
    mx_noise_float,
    positionWorld,
    positionView,
    positionViewDirection,
    normalView,
    smoothstep,
    texture,
    uniform,
    vec2,
    vec3,
    dFdx,
    dFdy,
    fwidth,
} from 'three/tsl'

function rotate(p: Node<'vec2'>, degrees: number) {
    const a = (degrees * Math.PI) / 180
    const x = Math.cos(a),
        y = Math.sin(a)
    return vec2(p.dot(vec2(x, -y)), p.dot(vec2(y, x)))
}

// MaterialX gradient noise. Offset and turn each octave to break shared lattice axes.
export function fbm(p: Node<'vec2'>) {
    const a = mx_noise_float(p)
    const b = mx_noise_float(rotate(p, 37).mul(2.83).add(vec2(8.17, 19.7)))
    const c = mx_noise_float(rotate(p, -53).mul(6.41).add(vec2(15.6, 3.24)))
    const d = mx_noise_float(rotate(p, 71).mul(14.37).add(vec2(3.8, 7.92)))
    return a.mul(0.38).add(b.mul(0.32)).add(c.mul(0.21)).add(d.mul(0.09))
}
function detail(map: Texture, metres: number) {
    const p = positionWorld.xz.div(metres)
    const base = texture(map, p)
    const second = texture(map, rotate(p, 43).mul(0.617).add(0.27))
    const near = smoothstep(14, 105, positionView.length()).oneMinus()
    return { base, near, grain: mix(second.rgb, base.rgb, near.mul(0.62)) }
}
function plaza(stone: Texture, land: { map: Texture; span: number }) {
    const p = positionWorld.xz
    const mask = texture(land.map, p.div(land.span).add(0.5))
    const paved = smoothstep(0.29, 0.71, mask.r.div(mask.g.max(0.001)))
    const near = smoothstep(22, 95, positionView.length()).oneMinus()
    const slab = texture(stone, p.div(6.4))
    const grain = slab.g.sub(0.5).mul(near)
    const surround = mask.b.div(mask.g.max(0.001)).saturate()
    const color = vec3(0.41, 0.397, 0.368)
        .mul(grain.mul(1.6).add(1))
        .mul(surround.mul(-0.41).add(1))
    return { color, paved, shade: mask.g }
}

export function groundNodes(
    stone: Texture,
    lawn: Texture,
    land?: { map: Texture; span: number; illumination: Texture },
) {
    const wet = uniform(0),
        water = uniform(0),
        frost = uniform(0)
    const p = positionWorld.xz
    const grass = detail(lawn, 5.6)
    const tint = fbm(p.div(38))
    const turf = mix(vec3(0.51, 0.59, 0.31), grass.grain, grass.near).mul(tint.mul(0.45).add(1))
    const paving = land && plaza(stone, land)
    const green = materialColor.rgb.mul(turf)
    const terrain = mix(
        paving ? mix(green, paving.color.mul(wet.mul(-0.32).add(1)), paving.paved) : green,
        vec3(0.64, 0.71, 0.78),
        frost.mul(tint.mul(0.37).add(0.92)).saturate(),
    ).mul(paving?.shade ?? 1)

    const { base, grain, near } = detail(stone, 4)
    const paint = attribute('color', 'vec3')
    const asphalt = paint.r.lessThan(0.1)
    const grit = paint.r
        .greaterThan(0.24)
        .select(base.g.sub(0.5).mul(1.45), grain.r.sub(0.5).mul(1.18))
        .mul(near)
    const field = fbm(p.div(21))
    // Soft wet fringe outside each pool. Filter the shoreline over a pixel at grazing angles.
    const edge = water.sub(0.5).sub(field.mul(1.6))
    const w = fwidth(edge).max(0.06)
    const coverage = asphalt.select(smoothstep(0, 0.24, water), 0)
    const pool = smoothstep(w.negate(), w, edge).mul(coverage)
    const damp = smoothstep(-0.24, 0.08, edge).mul(coverage)
    const compact = grain.b.sub(0.5).mul(near)
    const snow = frost.mul(field.mul(0.58).add(0.88)).mul(asphalt.select(0.78, 1)).saturate()
    const shade = wet.mul(0.42).add(damp.mul(0.12)).add(pool.mul(0.16)).oneMinus()
    const road = paint
        .mul(grit.add(1))
        .mul(shade)
        .mul(asphalt.select(field.mul(0.29).add(1), 1))
    const sheen = normalView.dot(positionViewDirection).abs().saturate().oneMinus().pow(2).mul(pool)
    const colorNode = mix(
        road.add(vec3(0.105, 0.14, 0.18).mul(sheen)),
        vec3(0.61, 0.68, 0.76).mul(compact.mul(0.3).add(1)),
        snow,
    )
    const stoneRoughness = wet.mul(-0.56).add(0.94).add(compact.mul(0.23))
    const roughnessNode = mix(
        mix(stoneRoughness, 0.085, pool),
        field.mul(0.17).add(0.87),
        snow,
    ).clamp(0.08, 1)

    const dx = dFdx(positionView),
        dy = dFdy(positionView)
    const s = dy.cross(normalView),
        t = normalView.cross(dx)
    const det = dx.dot(s)
    const bump = s
        .mul(dFdx(grit))
        .add(t.mul(dFdy(grit)))
        .mul(det.sign())
        .div(det.abs().max(0.000001))
    const normalNode = normalView
        .add(bump.mul(0.004).mul(pool.oneMinus()).mul(snow.oneMinus()))
        .normalize()
    const darkness = uniform(0)
    const radiance = land
        ? texture(land.illumination, p.div(land.span).add(0.5))
              .a.mul(smoothstep(1, 5, positionWorld.y.abs()).oneMinus())
              .mul(darkness)
              .mul(vec3(0.83, 0.61, 0.36))
        : vec3(0)
    return {
        wet,
        water,
        frost,
        darkness,
        terrain,
        lawnLight: radiance.mul(terrain),
        paintLight: radiance.mul(paint),
        road: { colorNode, roughnessNode, normalNode, emissiveNode: radiance.mul(colorNode) },
    }
}
