import { sandCover } from './weather'
import type { Scans } from './streetAssets'
import type { Texture } from 'three'
import type { Node } from 'three/webgpu'
import {
    color,
    float,
    attribute,
    materialColor,
    mix,
    mx_noise_float,
    positionWorld,
    positionView,
    positionViewDirection,
    normalView,
    cameraViewMatrix,
    vec4,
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
    const district = mx_noise_float(p.div(42)).mul(0.12).add(0.96)
    const color = vec3(0.34, 0.335, 0.32)
        .mul(district)
        .mul(grain.mul(1.6).add(1))
        .mul(surround.mul(-0.41).add(1))
    return { color, paved, shade: mask.g }
}

export function wornInk() {
    const grain = mx_noise_float(positionWorld.xz.mul(34))
    return smoothstep(0.18, 0.54, grain)
        .mul(0.51)
        .mul(smoothstep(6, 42, positionView.length()).oneMinus())
        .oneMinus()
}

// Texture coordinates are projected on world XZ, including on graded roads.
// Transform the sampled slope into view space without synthetic mesh UVs.
function groundNormal(texel: Node<'vec4'>, scale: Node<'float'>) {
    const slope = texel.xy.mul(2).sub(1).mul(scale)
    return normalView.add(cameraViewMatrix.mul(vec4(slope.x, 0, slope.y, 0)).xyz).normalize()
}
export function groundNodes(
    stone: Texture,
    lawn: Texture,
    land?: { map?: Texture; span: number; illumination: Texture },
    scans?: Scans,
) {
    const wet = uniform(0),
        water = uniform(0),
        frost = uniform(0)
    const p = positionWorld.xz
    const grass = detail(lawn, 5.6)
    const tint = fbm(p.div(38))
    const turf = mix(vec3(0.51, 0.59, 0.31), grass.grain, grass.near).mul(tint.mul(0.45).add(1))
    const paving = land?.map && plaza(stone, { map: land.map, span: land.span })
    const grassScan = scans && detail(scans.grass.diffuse, 4.6)
    const green = materialColor.rgb
        .mul(turf)
        .mul(grassScan ? mix(1, grassScan.grain.g.mul(6.3).add(0.26), grassScan.near) : 1)
    const lawnAmount = grass.near.mul(paving ? paving.paved.oneMinus() : 1)
    const terrain = mix(
        mix(
            paving ? mix(green, paving.color.mul(wet.mul(-0.32).add(1)), paving.paved) : green,
            vec3(0.46, 0.33, 0.19),
            sandCover.mul(0.84),
        ),
        vec3(0.64, 0.71, 0.78),
        frost.mul(tint.mul(0.37).add(0.92)).saturate(),
    ).mul(paving?.shade ?? 1)

    const { grain, near } = detail(stone, 4)
    const tile = attribute('paving', 'vec3')
    const walk = tile.z.greaterThan(0)
    const curb = tile.y.lessThan(0.15)
    const stoneUv = walk.select(tile.xy.div(4), p.div(5))
    const base = texture(stone, stoneUv)
    const joint = (value: Node<'float'>, footprint = fwidth(value)) => {
        const delta = footprint.max(0.0001)
        return smoothstep(0.003, delta.add(0.003), value.add(0.5).fract().sub(0.5).abs())
            .oneMinus()
            .mul(smoothstep(0.025, 0.1, delta).oneMinus())
    }
    // Differentiate continuous station, never the half-brick offset at row boundaries.
    const row = tile.y.sub(0.15).div(0.25)
    const column = tile.x.div(0.5).add(row.floor().mul(0.5).fract())
    const variation = mx_noise_float(vec2(column.floor(), row.floor()).mul(0.371))
    const seams = joint(column, fwidth(tile.x).mul(2)).max(joint(row))
    const brick = color('#b5b1aa')
        .mul(variation.mul(near).mul(0.15).add(1))
        .mul(seams.mul(-0.37).add(1))
    const granite = color('#9fa7ad').mul(
        joint(tile.x)
            .max(joint(tile.y.sub(0.15)))
            .mul(-0.39)
            .add(1),
    )
    const edgeWidth = fwidth(tile.y).max(0.001)
    const band = smoothstep(
        edgeWidth.negate(),
        edgeWidth,
        tile.y.sub(0.8).abs().sub(0.15),
    ).oneMinus()
    const rib = tile.y.sub(0.65).div(0.075).fract().sub(0.5)
    const relief = smoothstep(0.13, 0.22, rib.abs())
        .oneMinus()
        .mul(rib.mul(-1.15).add(0.07))
        .mul(smoothstep(0.006, 0.035, edgeWidth).oneMinus())
    const tactile = color('#d8ac2e')
        .mul(relief.add(1))
        .mul(joint(tile.x.div(0.3)).mul(-0.29).add(1))
    const slab = curb.select(
        granite,
        mix(brick, tactile, tile.z.greaterThanEqual(1.5).select(band, 0)),
    )
    const paint = attribute('color', 'vec3')
    const asphalt = paint.r.lessThan(0.1)
    const grit = walk
        .select(
            base.b.sub(0.5).mul(0.21),
            paint.r.greaterThan(0.24).select(base.g.sub(0.5).mul(1.45), grain.r.sub(0.5).mul(1.18)),
        )
        .mul(near)
    const coords = attribute('lane', 'vec2')
    const tracks = smoothstep(0.055, 0.37, coords.x.abs().sub(0.76).abs()).oneMinus()
    const braking = smoothstep(1, 16, coords.y)
        .oneMinus()
        .mul(smoothstep(0.2, 1.2, coords.y))
    const wear = tracks.mul(braking.mul(0.16).add(0.08)).mul(near)
    const asphaltUv = p.div(4.8)
    const scan = scans && detail(scans.asphalt.diffuse, 4.8)
    const grainTone =
        scans && scan
            ? mix(
                  texture(scans.paving.diffuse, stoneUv).g.mul(3.4).add(0.32),
                  scan.grain.g.mul(17).add(0.32),
                  asphalt.select(1, 0),
              ).clamp(0.42, 1.76)
            : float(1)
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
    const road = walk
        .select(slab, paint)
        .mul(grit.add(1))
        .mul(mix(1, grainTone, near.mul(walk.select(0.15, 1))))
        .mul(wear.oneMinus())
        .mul(shade)
        .mul(asphalt.select(field.mul(0.29).add(1), 1))
    const sheen = normalView.dot(positionViewDirection).abs().saturate().oneMinus().pow(2).mul(pool)
    const colorNode = mix(
        mix(
            road.add(vec3(0.105, 0.14, 0.18).mul(sheen)),
            vec3(0.42, 0.29, 0.15),
            sandCover.mul(field.mul(0.26).add(0.8)).saturate(),
        ),
        vec3(0.61, 0.68, 0.76).mul(compact.mul(0.3).add(1)),
        snow,
    )
    const micro = scans
        ? asphalt.select(
              texture(scans.asphalt.rough, asphaltUv).r,
              texture(scans.paving.rough, stoneUv).r,
          )
        : grain.b
    const stoneRoughness = wet
        .mul(-0.56)
        .add(0.94)
        .add(compact.mul(0.23))
        .add(micro.sub(0.55).mul(near).mul(0.42))
        .sub(wear)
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
    const scannedNormal = scans
        ? groundNormal(
              asphalt.select(
                  texture(scans.asphalt.normal, asphaltUv),
                  texture(scans.paving.normal, stoneUv),
              ),
              near.mul(0.62),
          )
        : normalView
    const normalNode = mix(
        normalView,
        scannedNormal,
        near.mul(pool.oneMinus()).mul(snow.oneMinus()),
    )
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
        lawnNormal: scans
            ? groundNormal(texture(scans.grass.normal, p.div(4.6)), lawnAmount.mul(0.5))
            : undefined,
        lawnRough: scans
            ? mix(0.94, texture(scans.grass.rough, p.div(4.6)).r, lawnAmount)
            : undefined,
        paint: paint.mul(wornInk()),
        radiance,
        lawnLight: radiance.mul(terrain),
        paintLight: radiance.mul(paint),
        road: { colorNode, roughnessNode, normalNode, emissiveNode: radiance.mul(colorNode) },
    }
}
