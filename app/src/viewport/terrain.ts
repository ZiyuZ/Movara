import type { WetLights } from './wetLights'
import { sandCover, surfaceWetness as wet, snowCover as frost, puddleCover as water } from './weather'
import type { Scans } from './streetAssets'
import type { Texture } from 'three'
import type { Node } from 'three/webgpu'
import type { aerialFrame } from '@/lib/orthophoto'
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
export function fbm(p: Node<'vec2'>, filter = false) {
    // Sky projection compresses noise near the horizon. Fade each octave
    // before its cells become smaller than a screen pixel.
    function octave(q: Node<'vec2'>) {
        const noise = mx_noise_float(q)
        if (!filter) return noise
        const span = fwidth(q)
        return noise.mul(smoothstep(0.35, 1, span.x.max(span.y)).oneMinus())
    }
    const a = octave(p)
    const b = octave(rotate(p, 37).mul(2.83).add(vec2(8.17, 19.7)))
    const c = octave(rotate(p, -53).mul(6.41).add(vec2(15.6, 3.24)))
    const d = octave(rotate(p, 71).mul(14.37).add(vec2(3.8, 7.92)))
    return a.mul(0.38).add(b.mul(0.32)).add(c.mul(0.21)).add(d.mul(0.09))
}
export function poolEdge(p: Node<'vec2'>, water: Node<'float'>, field = fbm(p.div(21))) {
    return water.sub(0.5).sub(field.mul(1.6))
}
function detail(map: Texture, metres: number) {
    const p = positionWorld.xz.div(metres)
    const base = texture(map, p)
    const second = texture(map, rotate(p, 43).mul(0.617).add(0.27))
    const near = smoothstep(14, 105, positionView.length()).oneMinus()
    return { base, near, grain: mix(second, base, near.mul(0.62)) }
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
export type GroundImage = ReturnType<typeof aerialFrame> & { image: Texture }

// Sample the overview on the excavated ground mesh itself. This keeps the
// tunnel mouths open and all road, bridge and water geometry in front of it.
function distantLand(base: Node<'vec3'>, aerial: GroundImage) {
    const span = vec2(aerial.width, aerial.height)
    const pos = vec2(positionWorld.x, positionWorld.z.negate()).add(vec2(aerial.x, aerial.y))
    const edge = pos.min(span.sub(pos))
    const inside = smoothstep(0, aerial.fade, edge.x.min(edge.y))
    const range = positionView.length()
    const distance = smoothstep(105, 355, range)
    const strength = mix(0.55, 0.94, smoothstep(400, 1350, range))
    const sample = texture(aerial.image, pos.div(span))
    // Keep some of the local hue at long range. Lighting, fog, sand and snow
    // still apply to the mixed albedo, including in the rear-view mirror.
    return mix(base, sample.rgb, inside.mul(distance).mul(sample.a).mul(strength))
}

export function groundNodes(
    stone: Texture,
    lawn: Texture,
    land?: { map?: Texture; span: number; illumination: Texture },
    scans?: Scans,
    patina?: Texture,
    reflections?: WetLights,
    aerial?: GroundImage,
) {
    const rain = uniform(0),
        seconds = uniform(0)
    const p = positionWorld.xz
    const grass = detail(scans?.grass ?? lawn, scans ? 4.6 : 5.6)
    const tint = fbm(p.div(38))
    const paving = land?.map && plaza(stone, { map: land.map, span: land.span })
    const lawnTone = vec3(0.51, 0.59, 0.31)
    const blades = scans ? lawnTone.mul(grass.grain.a.pow(2.2).mul(6.3).add(0.26)) : grass.grain.rgb
    const green = materialColor.rgb
        .mul(mix(lawnTone, blades, grass.near))
        .mul(tint.mul(0.45).add(1))
    const lawnAmount = grass.near.mul(paving ? paving.paved.oneMinus() : 1)
    const landscape = aerial ? distantLand(green, aerial) : green
    const terrain = mix(
        mix(
            paving ? mix(landscape, paving.color.mul(wet.mul(-0.32).add(1)), paving.paved) : landscape,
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
    // Physical bevels follow the two brick axes, including curved walks.
    const brickEdge = column.add(0.5).fract().sub(0.5).abs().mul(0.5)
        .min(row.add(0.5).fract().sub(0.5).abs().mul(0.25))
    const bevel = smoothstep(0.001, 0.007, brickEdge).oneMinus()
        .mul(smoothstep(0.002, 0.014, fwidth(tile.x).max(fwidth(tile.y))).oneMinus())
    const grime = smoothstep(0.15, 0.44, tile.y).oneMinus()
        .mul(mx_noise_float(p.mul(1.7)).mul(0.12).add(0.16))
    const brick = color('#b3ada1')
        .mul(variation.mul(near).mul(0.24).add(1))
        .mul(grime.oneMinus())
        .mul(seams.mul(-0.37).add(1))
    const granite = color('#9fa7ad').mul(
        joint(tile.x)
            .max(joint(tile.y.sub(0.15)))
            .mul(-0.39)
            .add(1),
    )
    // Furniture occupies the kerb strip. Follow the walking centreline
    // (including width transitions) so the guide stays between obstacles.
    const fromGuide = tile.y.sub(tile.z.mul(0.5))
    const edgeWidth = fwidth(fromGuide).max(0.001)
    const band = smoothstep(
        edgeWidth.negate(),
        edgeWidth,
        fromGuide.abs().sub(0.15),
    ).oneMinus()
    const rib = fromGuide.div(0.075).fract().sub(0.5)
    const relief = smoothstep(0.13, 0.22, rib.abs())
        .oneMinus()
        .mul(rib.mul(-1.15).add(0.07))
        .mul(smoothstep(0.006, 0.035, edgeWidth).oneMinus())
    const tactile = color('#d8ac2e')
        .mul(relief.add(1))
        .mul(joint(tile.x.div(0.3)).mul(-0.29).add(1))
    const slab = curb.select(
        granite,
        mix(brick, tactile, band.mul(smoothstep(1.46, 1.49, tile.z))),
    )
    const paint = attribute('color', 'vec3')
    const asphalt = paint.r.lessThan(0.1)
    const grit = walk
        .select(
            base.b.sub(0.5).mul(0.21),
            paint.r.greaterThan(0.24).select(base.g.sub(0.5).mul(1.45), grain.r.sub(0.5).mul(1.18)),
        )
        .mul(near)
    const scan = scans && detail(scans.asphalt, 4.8)
    const slabScan = scans && texture(scans.paving, stoneUv)
    const scanned = scan && slabScan && asphalt.select(scan.base, slabScan)
    const grainTone =
        scan && slabScan
            ? asphalt
                  .select(scan.grain.a.pow(2.2).mul(17), slabScan.a.pow(2.2).mul(3.4))
                  .add(0.32)
                  .clamp(0.42, 1.76)
            : float(1)
    const field = fbm(p.div(21))
    const aging = patina && texture(patina, rotate(p, 17).div(16).add(tint.mul(0.075)))
    const cracks = aging ? aging.r.mul(smoothstep(-0.26, 0.28, tint)).mul(near) : float(0)
    const dirt = aging ? aging.g.mul(near) : float(0)
    const litter = patina
        ? texture(patina, rotate(p, -26).div(9))
              .b.mul(walk.select(smoothstep(0.09, 0.55, tile.y).oneMinus(), 0))
              .mul(smoothstep(2, 18, positionView.length()).oneMinus())
        : float(0)
    // Soft wet fringe outside each pool. Filter the shoreline over a pixel at grazing angles.
    const edge = poolEdge(p, water, field)
    const w = fwidth(edge).max(0.095)
    const coverage = asphalt.select(smoothstep(0, 0.24, water), 0)
    const pool = smoothstep(w.negate(), w, edge).mul(coverage)
    const damp = smoothstep(-0.24, 0.08, edge).mul(coverage)
    const compact = grain.b.sub(0.5).mul(near)
    const snow = frost.mul(field.mul(0.58).add(0.88)).mul(asphalt.select(0.78, 1)).saturate()
    // Local aggregate and the broad drainage field break up the sheen
    // between puddles. Reuse existing samples and fade fine variation at range.
    const micro = scan && slabScan ? asphalt.select(scan.grain.b, slabScan.b) : grain.b
    const pores = micro.sub(0.58).mul(near)
    const film = wet.mul(field.mul(-0.56).add(0.88).sub(pores.mul(0.32))).saturate()
    const shade = film.mul(0.43).add(damp.mul(0.1)).add(pool.mul(0.12)).oneMinus()
    const road = walk
        .select(slab, paint)
        .mul(grit.add(1))
        .mul(mix(1, grainTone, near.mul(walk.select(0.15, 1))))
        .mul(asphalt.select(cracks.mul(0.56).add(dirt.mul(0.21)).oneMinus(), 1))
        .mul(shade)
        .mul(asphalt.select(field.mul(0.29).add(1), 1))
    const sheen = normalView.dot(positionViewDirection).abs().saturate().oneMinus().pow(2).mul(pool)
    const colorNode = mix(
        mix(
            mix(road, vec3(0.34, 0.134, 0.026).mul(shade), litter).add(
                vec3(0.046, 0.056, 0.072).mul(sheen),
            ),
            vec3(0.42, 0.29, 0.15),
            sandCover.mul(field.mul(0.26).add(0.8)).saturate(),
        ),
        vec3(0.61, 0.68, 0.76).mul(compact.mul(0.3).add(1)),
        snow,
    )
    const stoneRoughness = film
        .mul(-0.55)
        .add(0.86)
        .sub(damp.mul(0.065))
        .add(compact.mul(0.23))
        .add(pores.mul(0.32))
        .sub(asphalt.select(dirt.mul(0.17), 0))
    const roughnessNode = mix(
        mix(stoneRoughness, 0.115, pool),
        field.mul(0.17).add(0.87),
        snow,
    ).clamp(0.08, 1)

    const dx = dFdx(positionView),
        dy = dFdy(positionView)
    const s = dy.cross(normalView),
        t = normalView.cross(dx)
    const det = dx.dot(s)
    const pavingRelief = walk.and(curb.not()).select(
        mix(bevel.mul(-0.54), smoothstep(0.08, 0.22, rib.abs()).oneMinus().mul(0.85)
            .mul(smoothstep(0.004, 0.023, edgeWidth).oneMinus()), band.mul(smoothstep(1.46, 1.49, tile.z))),
        0,
    )
    const height = grit.add(pavingRelief)
    const bump = s
        .mul(dFdx(height))
        .add(t.mul(dFdy(height)))
        .mul(det.sign())
        .div(det.abs().max(0.000001))
    const scannedNormal = scanned ? groundNormal(scanned, near.mul(0.44)) : normalView
    // Expanding impact rings in standing water. Filter before the ring becomes subpixel.
    const cells = rotate(p, 23).mul(2.7)
    const seed = mx_noise_float(cells.floor().mul(0.619))
    const age = seconds.mul(seed.mul(0.38).add(1.38)).add(seed.mul(19)).fract()
    const radial = cells
        .fract()
        .sub(0.5)
        .sub(vec2(seed, seed.mul(7).fract().sub(0.5)).mul(0.18))
    const wave = radial.length().sub(age.mul(0.39))
    const ripple = smoothstep(0.008, 0.078, wave.abs())
        .oneMinus()
        .mul(wave.mul(29))
        .mul(age.oneMinus())
        .mul(pool)
        .mul(rain)
        .mul(smoothstep(0.035, 0.145, fwidth(cells).length()).oneMinus())
    const offset = radial.div(radial.length().max(0.015)).mul(ripple.mul(0.071))
    const rainNormal = cameraViewMatrix.mul(
        vec4(rotate(offset, -23).x, 0, rotate(offset, -23).y, 0),
    ).xyz
    const normalNode = mix(
        normalView,
        scannedNormal,
        near.mul(pool.oneMinus()).mul(snow.oneMinus()),
    )
        .add(rainNormal)
        .add(bump.mul(0.004).mul(pool.oneMinus()).mul(snow.oneMinus()))
        .normalize()
    const darkness = uniform(0)
    const radiance = land
        ? texture(land.illumination, p.div(land.span).add(0.5))
              .r.mul(smoothstep(1, 5, positionWorld.y.abs()).oneMinus())
              .mul(darkness)
              .mul(vec3(0.91, 0.66, 0.39))
        : vec3(0)
    const lampLight = reflections?.highlight(
        normalNode,
        asphalt.select(wet.mul(0.18).add(pool.mul(0.66)).mul(snow.oneMinus()).mul(near), 0),
    )
    const grassRough = scans ? mix(0.94, grass.base.b, lawnAmount) : float(0.94)
    return {
        rain,
        seconds,
        darkness,
        terrain,
        lawnNormal: scans ? groundNormal(grass.base, lawnAmount.mul(0.5)) : undefined,
        lawnRough: paving
            ? mix(
                  grassRough,
                  wet.mul(-0.5).add(0.86).add(tint.mul(0.13)),
                  paving.paved.mul(frost.oneMinus()),
              )
            : grassRough,
        paint: paint.mul(wornInk()),
        radiance,
        lawnLight: radiance.mul(terrain),
        paintLight: radiance.mul(paint),
        road: {
            colorNode,
            roughnessNode,
            normalNode,
            emissiveNode: radiance.mul(colorNode).add(lampLight ?? vec3(0)),
        },
    }
}
