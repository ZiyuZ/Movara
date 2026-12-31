import { CanvasTexture, LinearFilter, NoToneMapping, type Camera, type Scene } from 'three'
import { RenderPipeline, type Node, type TextureNode, type WebGPURenderer } from 'three/webgpu'
import {
    Fn,
    If,
    uniform,
    mix,
    pass,
    renderOutput,
    rtt,
    smoothstep,
    texture,
    uv,
    vec2,
    vec3,
    vec4,
} from 'three/tsl'
import { useCamera } from '@/store/camera'
import { sky } from './weather'

// R: drop height, G: thin film, B: blade coverage. Only this field is uploaded,
// never the scene pixels. One texel spans roughly a millimetre on the glass.
function surface(width: number, height: number) {
    const canvas = document.createElement('canvas')
    canvas.width = width
    canvas.height = height
    return canvas.getContext('2d')!
}
type Drop = { x: number; y: number; radius: number; life: number; drift: number }
const period = 2 * Math.PI
const pivots = [478, 928],
    radius = 496
export type BladeMotion = { phase: number; rate: number; water: number }
class Glass {
    private field = surface(960, 540)
    private film = surface(960, 540)
    private bead = surface(40, 40)
    readonly map = new CanvasTexture(this.field.canvas)
    private drops: Drop[] = []
    private grid = new Int32Array(128 * 69)
    // Water carried along each rubber blade, bucketed from heel to tip.
    private blades = pivots.map(() => new Float32Array(48))
    readonly blade: BladeMotion = { phase: 0, rate: 0, water: 0 }
    private rest = 0
    private previousRain = 0
    private seed = 7
    private pending = 0
    constructor() {
        this.map.flipY = false
        this.map.generateMipmaps = false
        this.map.minFilter = LinearFilter
        const rim = this.bead.createRadialGradient(20, 20, 0, 20, 20, 20)
        rim.addColorStop(0, '#ff5600')
        rim.addColorStop(0.55, '#d04700')
        rim.addColorStop(0.88, '#752500')
        rim.addColorStop(1, 'rgba(48,12,0,0)')
        this.bead.fillStyle = rim
        this.bead.fillRect(0, 0, 40, 40)
    }
    reset() {
        this.drops.length = 0
        for (const blade of this.blades) blade.fill(0)
        this.blade.phase = this.rest = this.pending = 0
        this.previousRain = 0
        this.seed = 7
        this.film.clearRect(0, 0, 960, 540)
    }
    private random() {
        this.seed = (Math.imul(1664525, this.seed) + 1013904223) >>> 0
        return this.seed / 4294967296
    }
    update(dt: number, speed: number, aspect: number, spray: number) {
        const { film, field, drops } = this
        const rain = Math.min(1.5, sky.rain * (0.64 + Math.min(1, speed / 18)) + spray)
        const wiper = useCamera.getState().wiper
        const fast = wiper === 'Fast wipe' || (wiper === 'Auto' && rain > 0.74)
        const blade = this.blade
        const previous = blade.phase
        blade.water = rain
        blade.rate = fast ? 1.22 : 0.76
        if (
            previous > 0 ||
            (wiper !== 'Wipers off' && (wiper !== 'Auto' || rain > 0.015) && (this.rest -= dt) <= 0)
        ) {
            blade.phase = Math.min(1, previous + dt * blade.rate)
        }
        const angle = (t: number) => 0.032 + 0.87 * (1 - Math.cos(period * t))
        // Include the reversal even when a slow frame spans the tip of a sweep.
        const low = Math.min(angle(previous), angle(blade.phase))
        const high =
            previous < 0.5 && blade.phase >= 0.5
                ? angle(0.5)
                : Math.max(angle(previous), angle(blade.phase))
        const span = Math.min(960, 540 * aspect)
        const sx = 960 / span,
            sy = (540 * aspect) / span
        const wiping = blade.phase > 0
        film.fillStyle = 'black'
        film.globalAlpha = 1 - Math.exp(-dt * 2.9)
        film.fillRect(0, 0, 960, 540)
        film.globalAlpha = 1
        // A weather preset can change while the simulation clock is stopped.
        this.pending += rain * dt * 350 + 175 * Math.max(0, rain - this.previousRain)
        this.previousRain = rain
        while (this.pending >= 1 && drops.length < 1150) {
            const r = 0.88 + this.random() ** 3 * 4.3
            drops.push({
                x: this.random() * 960,
                y: this.random() * 540,
                radius: r,
                life: 0.75 + this.random() * 4.8,
                drift: this.random() - 0.5,
            })
            this.pending--
        }
        this.pending %= 1
        this.grid.fill(-1)
        let count = 0
        for (const drop of drops) {
            if ((drop.life -= dt) <= 0) continue
            const r = drop.radius
            const dx =
                dt * (sky.wind_intensity * 12 + (drop.x - 480) * speed * 0.004 + drop.drift * 15)
            // Above city-cruising speed the slipstream pulls large beads up
            // the sloping glass. Beads below the runoff threshold stay pinned.
            const dy = dt * (102 - Math.min(240, speed * speed * 0.48))
            const slip = Math.max(0, r - 2.65)
            drop.x += dx * slip
            drop.y += dy * slip
            if (drop.y < 0 || drop.y > 545 || drop.x < 0 || drop.x >= 960) continue
            const cell = Math.floor(drop.x / 8) + 128 * Math.floor(drop.y / 8)
            const other = drops[this.grid[cell]]
            if (
                other &&
                Math.abs(other.x - drop.x) + Math.abs(other.y - drop.y) < other.radius + r
            ) {
                other.radius = Math.min(7, Math.cbrt(other.radius ** 3 + r ** 3))
                other.life = Math.max(drop.life, other.life)
                continue
            }
            if (slip > 0) {
                film.beginPath()
                film.moveTo(drop.x - dx * slip, drop.y - dy * slip)
                film.lineTo(drop.x, drop.y)
                film.lineWidth = r * 0.85
                film.strokeStyle = '#215700'
                film.stroke()
            }
            this.grid[cell] = count
            drops[count++] = drop
        }
        drops.length = count
        if (wiping) {
            film.save()
            for (const [i, x] of pivots.entries()) {
                const y = 561
                const load = this.blades[i]
                // The same sweep removes old film and collects the intercepted
                // beads. Dry wipes must not create water.
                film.beginPath()
                film.arc(x, y, radius * 0.57, Math.PI + low - 0.018, Math.PI + high + 0.018)
                film.lineWidth = radius * 0.86
                film.strokeStyle = 'black'
                film.stroke()
                let kept = 0
                for (const drop of drops) {
                    const u = x - drop.x,
                        v = y - drop.y
                    const a = Math.atan2(v, u),
                        d = Math.hypot(u, v) / radius
                    if (a >= low - 0.018 && a <= high + 0.018 && d >= 0.14 && d <= 1) {
                        const index = Math.round(((d - 0.14) * (load.length - 1)) / 0.86)
                        load[index] = Math.min(1, load[index] + drop.radius ** 3 / 78)
                    } else drops[kept++] = drop
                }
                drops.length = kept
                // Surface tension spreads water into adjacent sections, with a
                // slight outward bias. Only wet rubber leaves fine trailing arcs.
                const decay = Math.exp(-dt * 3.1)
                const spread = 1 - Math.exp(-dt * 12)
                let previousLoad = 0
                for (let j = 0; j < load.length; j++) {
                    const current = load[j]
                    load[j] =
                        decay *
                        (current * (1 - spread) +
                            spread * (previousLoad * 0.62 + (load[j + 1] ?? 0) * 0.38))
                    previousLoad = current
                    if (load[j] < 0.035) continue
                    const r = radius * (0.14 + (0.86 * j) / (load.length - 1))
                    film.globalAlpha = Math.min(1, load[j] * 1.8)
                    film.lineWidth = 0.8 + load[j]
                    film.strokeStyle = '#0b4800'
                    film.beginPath()
                    film.arc(x, y, r, Math.PI + low, Math.PI + high)
                    film.stroke()
                }
                film.globalAlpha = 1
            }
            film.restore()
        }
        field.fillStyle = 'black'
        field.fillRect(0, 0, 960, 540)
        field.drawImage(film.canvas, 0, 0)
        for (const d of drops) {
            const rx = d.radius * sx,
                ry = d.radius * sy * (1 + Math.max(0, d.radius - 2.65) * 0.17)
            field.globalAlpha = Math.min(1, d.life * 3, d.radius * 0.33)
            field.drawImage(this.bead.canvas, d.x - rx, d.y - ry, 2 * rx, 2 * ry)
        }
        field.globalAlpha = 1
        if (wiping) {
            const theta = angle(blade.phase)
            field.save()
            field.lineCap = 'round'
            for (const [i, x] of pivots.entries()) {
                const y = 561,
                    dx = Math.cos(theta) * radius,
                    dy = Math.sin(theta) * radius
                // A broken ridge of water travels immediately ahead of the blade.
                const side = ((blade.phase < 0.5 ? 1 : -1) * 6) / radius
                const load = this.blades[i]
                for (let j = 0; j < load.length; j++) {
                    if (load[j] < 0.03) continue
                    const t = 0.14 + (0.86 * j) / (load.length - 1)
                    const u = x - t * dx + side * dy,
                        v = y - t * dy - side * dx
                    const r = 2 + 5 * load[j]
                    field.globalAlpha = Math.min(1, load[j] * 2)
                    field.drawImage(this.bead.canvas, u - r, v - r, 2 * r, 2 * r)
                }
                field.globalAlpha = 1
                field.strokeStyle = '#0000ff'
                field.lineWidth = 5
                field.beginPath()
                field.moveTo(x + 0.045 * span, y)
                field.lineTo(x - 0.54 * dx, y - 0.54 * dy)
                field.stroke()
                field.lineWidth = 8
                field.beginPath()
                field.moveTo(x - 0.14 * dx, y - 0.14 * dy)
                field.quadraticCurveTo(
                    x - 0.57 * dx + dy * 0.014,
                    y - 0.57 * dy - dx * 0.014,
                    x - dx,
                    y - dy,
                )
                field.stroke()
            }
            field.restore()
            if (blade.phase >= 1) {
                blade.phase = 0
                for (const blade of this.blades) blade.fill(0)
                this.rest = wiper === 'Auto' ? Math.max(0, 2.4 - 4 * rain) : 0
            }
        }
        this.map.needsUpdate = true
    }
}

// High quality can composite in the existing SMAA output pass. On dry frames
// the uniform branch skips all refraction taps and there is no canvas upload.
export function windshield(source: TextureNode) {
    const glass = new Glass()
    const enabled = uniform(0)
    const p = uv()
    const field = texture(glass.map, p)
    const dx = vec2(1 / 960, 0),
        dy = vec2(0, 1 / 540)
    const slope = vec2(
        field.sample(p.add(dx)).r.sub(field.sample(p.sub(dx)).r),
        field.sample(p.add(dy)).r.sub(field.sample(p.sub(dy)).r),
    )
    // The thick centre and steep meniscus bend rays by different amounts.
    // Sample the actual view for the small inverted highlights in each bead.
    const bending = slope.mul(vec2(0.016, 0.028)).mul(field.r.mul(1.7).add(0.85))
    const bent = p.add(bending)
    const center = mix(source.rgb, source.sample(bent).rgb, field.r.mul(3).saturate())
    const fringe = field.g.mul(0.55).add(slope.length().mul(0.42)).saturate()
    const blur = source
        .sample(bent.add(dx.mul(4)))
        .rgb.add(source.sample(bent.sub(dx.mul(4))).rgb)
        .add(source.sample(bent.add(dy.mul(6))).rgb)
        .add(source.sample(bent.sub(dy.mul(6))).rgb)
        .mul(0.25)
    const rim = smoothstep(0.17, 0.98, slope.y.negate().add(slope.x.mul(0.21)))
    // Glass rims pick up incident sky and streetlights. Keep them dark in unlit streets.
    const reflection = source
        .sample(p.sub(bending.mul(2.8)))
        .rgb.mul(0.48)
        .add(blur.mul(0.21))
    const water = mix(center, blur, fringe)
        .mul(field.r.mul(-0.18).add(1))
        .add(blur.mul(fringe.mul(0.55)))
        .add(reflection.mul(rim))
    const result = vec4(mix(water, vec3(0.009, 0.012, 0.015), field.b), 1)
    const output = Fn(() => {
        const color = source.toVar()
        If(enabled.greaterThan(0), () => {
            color.assign(result)
        })
        return color
    })()
    let last = -1,
        owner = '',
        previousWeather = -1,
        dry = 0
    return {
        output,
        enabled,
        blade: glass.blade,
        update(id: string, time: number, speed: number, aspect: number, spray: number) {
            const wiper = useCamera.getState().wiper
            const wet = sky.rain + spray > 0.005 || wiper === 'Fast wipe' || wiper === 'Slow wipe'
            // A dry windshield has no history to clear on subsequent frames.
            if (id !== owner || (last >= 0 && (time < last || time - last > 1))) {
                glass.reset()
                owner = id
                last = -1
                dry = 6
            }
            if (wet) dry = 0
            if (dry >= 6) return false
            if (time !== last || Math.abs(previousWeather - sky.rain) > 0.02) {
                previousWeather = sky.rain
                const dt = last < 0 ? 0 : time - last
                glass.update(dt, speed, aspect, spray)
                if (!wet) dry += dt
                last = time
            }
            enabled.value = 1
            return true
        },
        dispose: () => glass.map.dispose(),
    }
}

// Without SMAA there is no resolved colour buffer. Allocate one on the
// first wet drive, and stop rendering into it as soon as the glass dries.
export function rainPipeline(renderer: WebGPURenderer, scene: Scene, camera: Camera, image?: Node) {
    const direct = image ? undefined : pass(scene, camera)
    const capture = image ? rtt(image, null, null, { depthBuffer: false }) : undefined
    const glass = windshield(capture ?? direct!.getTextureNode())
    const pipeline = new RenderPipeline(
        renderer,
        image ? renderOutput(glass.output, NoToneMapping, renderer.outputColorSpace) : glass.output,
    )
    if (image) pipeline.outputColorTransform = false
    return {
        glass,
        render: () => pipeline.render(),
        dispose() {
            pipeline.dispose()
            glass.dispose()
            capture?.dispose()
            direct?.dispose()
        },
    }
}

// Only the wake of a nearby, moving lead vehicle adds water to this windscreen.
export function leadingSpray(
    frame: import('@/generated').Frame,
    car: import('@/generated').EntitySnapshot,
) {
    const water = Math.max(sky.road_wetness, sky.puddle_cover)
    if (water < 0.15) return 0
    const { position: p, yaw } = car.pose,
        x = Math.cos(yaw),
        y = Math.sin(yaw)
    let mist = 0
    for (const other of frame.snapshot.entities) {
        if (
            other === car ||
            other.speed < 2 ||
            other.kind === 'Cyclist' ||
            other.kind === 'Pedestrian'
        )
            continue
        const q = other.pose.position
        const u = (q.x - p.x) * x + (q.y - p.y) * y
        if (u < 2 || u > 19 || Math.abs(q.z - p.z) > 2) continue
        const side = Math.abs((q.y - p.y) * x - (q.x - p.x) * y)
        if (side > 2.8 || Math.cos(other.pose.yaw - yaw) < 0.7) continue
        mist = Math.max(mist, (1 - u / 19) * (1 - side / 2.8) * Math.min(1, other.speed / 13))
    }
    return mist * water * 0.77
}
