import { afterCrash } from '@/store/afterCrash'
import type { WetLights } from './wetLights'
import type { StreetVisibility } from './streetVisibility'
import type { ParkedVehicles } from './parkedVehicles'
import { NearbyCars } from './nearbyCars'
import {
    carColor,
    coatColor,
    deliveryYellow,
    frameColor,
    sharedBlue,
} from './actorMaterials'
import { frames, poweredStyle, TwoWheelerGeometry, type Style } from './twoWheelers'
import { motorcycle, useActorFolder, useFleet } from '@/store/actorAssets'
import { usePreparation } from '@/store/loading'
import { tireSpray } from './tireSpray'
import { initInstanceColors, publishBatch } from './instanceUpdates'
import { usePreferences } from '@/store/preferences'
import { ModelLibrary, type BikeFit } from './models'
import { sidewalkHeight } from './sidewalkHeight'
import type { NetworkView } from '@/generated'
import { recorder } from '@/store/recorder'
import { boardings } from '@/store/boarding'
import { boardingPose } from './boarding'
import { useEffect, useMemo, useRef, useState } from 'react'
import { extend, useFrame, type ThreeEvent } from '@react-three/fiber'
import { VehicleGeometry, WheelGeometry } from './VehicleGeometry'
import { ContactShade } from './ContactShade'
import { packColor } from './backpacks'
import {
    SpotLight,
    MathUtils,
    DataTexture,
    LinearFilter,
    Matrix4,
    Color,
    DoubleSide,
    InstancedMesh,
    Object3D,
    Vector3,
    Vector2,
} from 'three'
import type { EntitySnapshot, RoadHazard } from '@/generated'
import { toEuler, toThree } from '@/lib/coords'
import { hasContact } from '@/store/frameBuffer'
import { lowBeamsOn } from './weather'
import { selectEntity, useCamera } from '@/store/camera'
import { useUI } from '@/store/uiStore'
import { followEye, indicatorLit, interpolate, observedActor, sampleForRender } from './pose'

const Shell = extend(VehicleGeometry)
const Shade = extend(ContactShade)
const Wheel = extend(WheelGeometry)
const jacket = [
    [0, -0.49],
    [0.38, -0.49],
    [0.43, -0.39],
    [0.39, -0.16],
    [0.46, 0.13],
    [0.49, 0.27],
    [0.454, 0.35],
    [0.285, 0.421],
    [0.185, 0.49],
    [0, 0.49],
].map(([r, y]) => new Vector2(r, y))
const basicBike = {
    seat: new Vector3(-0.15, 0.91, 0),
    hand: new Vector3(0.44, 1.053, 0.262),
    crank: new Vector3(0, 0.315, 0),
}
const skinTones = ['#bd8968', '#cf9975', '#a76d50', '#e2b192', '#885738'].map((v) => new Color(v))
const hairColors = ['#2a2320', '#49352e', '#231e1b', '#695a4d'].map((v) => new Color(v))
const Chassis = extend(TwoWheelerGeometry)
const taxiBeacon = new Color('#183474')
const chassis = {
    step: <Chassis args={['step']} />,
    courier: <Chassis args={['courier']} />,
    scooter: <Chassis args={['scooter']} />,
    commuter: <Chassis args={['commuter']} />,
    roadster: <Chassis args={['roadster']} />,
    sport: <Chassis args={['sport']} />,
} satisfies Record<Style, React.JSX.Element>
const parts = {
    ...chassis,
    shade: <Shade />,
    jacket: <latheGeometry args={[jacket, 16]} />,
    body: <Shell args={['body']} />,
    cabin: <Shell args={['glass']} />,
    trim: <boxGeometry />,
    cylinder: <cylinderGeometry args={[0.5, 0.5, 1, 14]} />,
    rim: <torusGeometry args={[0.458, 0.042, 4, 16]} />,
    wheel: <Wheel args={[false]} />,
    distant: <boxGeometry />,
    distantRound: <cylinderGeometry args={[0.5, 0.46, 1, 7]} />,
    lamp: <boxGeometry />,
    limb: <cylinderGeometry args={[0.47, 0.39, 1, 12]} />,
    head: <sphereGeometry args={[0.5, 12, 9]} />,
    tire: <Wheel args={[true]} />,
    cone: <cylinderGeometry args={[0.08, 0.5, 1, 10]} />,
    rubble: <dodecahedronGeometry args={[0.5]} />,
    halo: <ringGeometry args={[0.957, 1, 64]} />,
}
type Part = keyof typeof parts
const keys = Object.keys(parts) as Part[]
const capacity = {
    shade: 7,
    step: 1,
    courier: 1,
    sport: 1,
    commuter: 1,
    scooter: 1,
    roadster: 1,
    jacket: 1,
    body: 1,
    cabin: 1,
    trim: 32,
    cylinder: 4,
    rim: 2,
    wheel: 6,
    distant: 8,
    distantRound: 5,
    lamp: 10,
    limb: 22,
    head: 19,
    tire: 2,
    cone: 1,
    rubble: 1,
    halo: 1,
}
const sides = [-1, 1]
const tandem = [-1, -0.62, 1]
const neutral = new Color(1, 1, 1)
const groundShade = new Color('#06090d')
const packTint = new Color()
const dark = new Color('#192431'),
    tire = new Color('#16191d')
const red = new Color(5.4, 0.004, 0.002),
    amber = new Color(6, 2, 0.012)
const alert = new Color(1, 0.035, 0.01),
    selected = new Color(0.05, 1, 0.84)

const colors = {
    silver: new Color('#bcc9d1'),
    steel: new Color('#737e89'),
    denim: new Color('#475f79'),
    plate: new Color('#e4e1d1'),
    tail: new Color('#7f161f'),
    headlight: new Color('#e6f5ff'),
    helmet: new Color('#e0ded8'),
    cone: new Color('#ff6615'),
    band: new Color('#fffbe2'),
    debris: new Color('#88482c'),
    pothole: new Color('#242328'),
    transit: new Color('#218684'),
    cargo: new Color('#de8226'),
    egoRing: new Color('#32bcf5'),
}
class Actors {
    meshes = new Map<Part, InstancedMesh>()
    ids = new Map<Part, number[]>()
    root = new Object3D()
    piece = new Object3D()

    close = true
    id = 0
    shoe = (x: number, z: number, length: number, width: number) =>
        this.add('shade', groundShade, x, 0.033, z, length, 1, width)
    tireContact = (x: number, z: number, length: number, width: number) =>
        this.add('shade', groundShade, x, 0.018, z, length, 1, width)
    bind(key: Part, mesh: InstancedMesh | null) {
        if (!mesh) {
            this.meshes.delete(key)
            return
        }
        initInstanceColors(mesh)
        if (key === 'shade') mesh.raycast = () => {}
        mesh.count = 0
        this.meshes.set(key, mesh)
        this.ids.set(key, [])
    }
    add(
        part: Part,
        color: Color,
        x: number,
        y: number,
        z: number,
        w: number,
        h: number,
        d: number,
        roll = 0,
        tilt = 0,
        turn = 0,
    ) {
        const mesh = this.meshes.get(part)
        if (!mesh || mesh.count >= mesh.instanceMatrix.count) return
        const p = this.piece
        p.position.set(x, y, z)
        p.scale.set(w, h, d)
        p.rotation.set(roll, turn, tilt, 'YZX')
        p.updateMatrix()
        p.matrix.premultiply(this.root.matrix)
        const index = mesh.count++
        mesh.setMatrixAt(index, p.matrix)
        mesh.setColorAt(index, color)
        const ids = this.ids.get(part)
        if (ids) ids[index] = this.id
    }
    // Outside the model library's full-detail radius, retain selectable
    // silhouettes, lights and gait. Never draw thousands of distant wheels,
    // hands and faces in each shadow cascade.
    far(e: EntitySnapshot, travel: number, blink: boolean, lowBeam: boolean, livery?: Color) {
        const h = e.height
        if (e.kind === 'Pedestrian') {
            const phase = Math.sin(travel * 2 * Math.PI / (h * .79))
            const pace = Math.min(1,Math.abs(e.speed)) * .32
            for (const side of sides)
                this.add('distant', e.id % 3 === 0 ? colors.denim : dark, side * pace * phase * .26,
                    h*.245, side*.09, .145, h*.49, .15, 0, side * phase * pace)
            this.add('distantRound', coatColor(e.id),0,h*.657,0,.34,h*.42,.49)
            this.add('distantRound', hairColors[e.id % hairColors.length],.03,h*.925,0,.22,h*.15,.22)
            return
        }
        if(e.kind==='Cyclist'||motorcycle(e.vehicle_body)) {
            const powered = e.kind !== 'Cyclist'
            const r=powered?.25:.32
            for (const side of sides)
                this.add('distantRound', tire,side*.57,r,0,r*2,powered?.15:.069,r*2,Math.PI/2)
            this.add('distant',frameColor(e),0,.53,0,1.21,powered?.45:.17,powered?.46:.16)
            this.add('distant',dark,-.05,.75,0,.33,.5,.41)
            this.add('distantRound',coatColor(e.id),-.05,1.164,0,.36,.65,.47,0,-.28)
            this.add('distantRound',powered?colors.helmet:hairColors[e.id%hairColors.length],.11,1.57,0,.25,.25,.25)
            return
        }
        if (!('Rectangle' in e.footprint)) return
        const {length:l,width:w}=e.footprint.Rectangle
        const bus=e.vehicle_body==='CityBus'
        const paint = livery ?? (bus && !e.vehicle_model ? colors.transit : carColor(e))
        const tall=bus || h>2
        const cabin=tall?l*.987:l*.64
        this.add('distant',dark,0,h*.2,0,l*.85,h*.39,w*.97)
        this.add('distant',paint,0,h*.461,0,l,h*.408,w)
        this.add('distant',dark,tall?0:-l*.052,h*.796,0,cabin,h*.268,w*.918)
        this.add('distant',paint,tall?0:-l*.056,h*.955,0,cabin*(tall?1:.79),h*.09,w*.9)
        if (e.vehicle_body === 'Taxi')
            this.add('distant', taxiBeacon, -0.1, h + 0.14, 0, 0.27, 0.22, 0.58)
        this.distantLights(e, blink, lowBeam)
    }
    distantLights(e: EntitySnapshot, blink: boolean, lowBeam: boolean) {
        if(!('Rectangle' in e.footprint)) return
        const {length:l,width:w}=e.footprint.Rectangle
        const h=e.height
        for(const side of sides){
            const signal=blink&&(side<0 ? e.left_blinker : e.right_blinker)
            if (lowBeam||signal) this.add('lamp',signal?amber:whiteLight,l*.5,h*.46,w*.356*side,.048,.118,.32)
            if (lowBeam||signal||e.brake_light) this.add('lamp',signal?amber:e.brake_light?red:runningLight,-l*.5,h*.5,w*.356*side,.048,.12,.34)
        }
    }
    // Keep the silhouette and wheelbase of large vehicles while their GLB
    // streams in, and when the user chooses the lightweight renderer.
    commercial(
        e: EntitySnapshot,
        l: number,
        w: number,
        h: number,
        blink: boolean,
        travel: number,
        steering: number,
        lowBeam: boolean,
        livery?: Color,
    ) {
        const bus = e.vehicle_body === 'CityBus'
        const refuse = e.vehicle_body === 'GarbageTruck'
        const mixer = e.vehicle_body === 'Mixer'
        const heavy = refuse || mixer
        const paint = livery ?? (bus ? colors.transit : heavy ? colors.cargo : colors.helmet)
        const radius = heavy || bus ? 0.49 : 0.355
        const cab = bus ? l : 2.28
        const top = bus ? h : h * 0.8
        const x = (l - cab) / 2
        this.add('trim', dark, 0, radius, 0, l * 0.98, 0.52, w * 0.83)
        this.add('trim', paint, x, (top + 0.34) / 2, 0, cab, top - 0.34, w * 0.965)
        this.add('trim', dark, x, top * 0.63, 0, cab + 0.02, top * 0.34, w * 0.98)
        if (bus) {
            for (let i = -4; i <= 4; i++)
                this.add('trim', paint, i * l * 0.107, top * 0.63, 0, 0.085, top * 0.35, w)
            this.add('trim', colors.silver, 0, top, 0, l * 0.55, 0.18, w * 0.72)
        } else {
            const cargoLength = l - cab - 0.16
            this.add(
                mixer ? 'cylinder' : 'trim',
                paint,
                -cab / 2,
                (h + 0.78) / 2,
                0,
                mixer ? w * 0.95 : cargoLength,
                mixer ? cargoLength : h - 0.78,
                w * 0.96,
                0,
                mixer ? 1.34 : 0,
            )
            if (refuse || e.vehicle_body === 'Ambulance')
                this.add(
                    'trim',
                    refuse ? colors.band : colors.tail,
                    -cab / 2,
                    h * 0.54,
                    0,
                    cargoLength + 0.025,
                    0.2,
                    w * 0.98,
                )
        }
        for (const side of sides) {
            for (const axle of heavy ? tandem : sides) {
                this.add(
                    'wheel',
                    neutral,
                    axle * l * 0.32,
                    radius,
                    side * w * 0.453,
                    radius * 2,
                    radius * 2,
                    w * 0.11,
                    0,
                    -travel / radius,
                    axle > 0 ? steering : 0,
                )
            }
            const z = side * w * 0.36
            this.add(
                'lamp',
                lowBeam ? whiteLight : colors.headlight,
                l * 0.5,
                0.77,
                z,
                0.03,
                0.11,
                0.34,
            )
            this.add(
                'lamp',
                e.brake_light ? red : lowBeam ? runningLight : colors.tail,
                -l * 0.496,
                0.67,
                z,
                0.06,
                0.14,
                0.3,
            )
            if (blink && (side < 0 ? e.left_blinker : e.right_blinker)) {
                for (const end of sides)
                    this.add('lamp', amber, end * 0.5 * l, 0.55, z, 0.04, 0.09, 0.2)
            }
            if (e.reverse_light) this.add('lamp', whiteLight, -0.5 * l, 0.82, z, 0.04, 0.07, 0.16)
        }
    }
    car(e: EntitySnapshot, blink: boolean, travel: number, steering: number, lowBeam: boolean, livery?: Color) {
        if (!('Rectangle' in e.footprint)) return
        const { length: l, width: w } = e.footprint.Rectangle,
            h = e.height
        if (e.vehicle_body && h > 2)
            return this.commercial(e, l, w, h, blink, travel, steering, lowBeam, livery)
        const paint = livery ?? carColor(
            e,
            e.kind === 'EgoVehicle' ? useFleet.getState().paint : undefined,
        )
        this.add('body', paint, 0, 0, 0, l, h, w)
        this.add('cabin', dark, 0, 0, 0, l, h, w)
        if (e.vehicle_body === 'Taxi')
            this.add('trim', taxiBeacon, -0.1, h + 0.14, 0, 0.27, 0.22, 0.58)
        this.add('trim', dark, 0, 0.155 * h, 0, 0.945 * l, 0.085 * h, 0.68 * w)
        this.add('trim', colors.plate, 0.507 * l, 0.3 * h, 0, 0.015, 0.113, 0.435)
        this.add('trim', dark, 0.501 * l, 0.396 * h, 0, 0.018, 0.056, w * 0.37)
        this.add('trim', colors.silver, 0.505 * l, 0.422 * h, 0, 0.014, 0.011, w * 0.37)
        this.add('trim', dark, -0.489 * l, 0.216 * h, 0, 0.063, 0.075, w * 0.75)
        this.add('trim', colors.plate, -0.499 * l, 0.34 * h, 0, 0.028, 0.106, 0.41)
        this.add('trim', dark, -0.5 * l, 0.48 * h, 0, 0.036, 0.083, 0.867 * w)
        this.add('trim', dark, 0.497 * l, 0.31 * h, 0, 0.019, 0.13, 0.69 * w)
        this.add(
            'lamp',
            e.brake_light ? red : lowBeam ? runningLight : colors.tail,
            -0.506 * l,
            0.488 * h,
            0,
            0.018,
            0.023,
            0.775 * w,
        )
        for (const side of sides) {
            for (const axle of sides) {
                const steer = axle > 0 ? steering : 0
                if (!this.close) {
                    this.add(
                        'cylinder',
                        tire,
                        axle * l * 0.32,
                        h * 0.205,
                        side * w * 0.434,
                        h * 0.41,
                        w * 0.115,
                        h * 0.41,
                        Math.PI / 2,
                        0,
                        steer,
                    )
                    continue
                }
                const spin = -travel / (h * 0.205)
                this.add(
                    'wheel',
                    neutral,
                    axle * l * 0.32,
                    h * 0.205,
                    side * w * 0.434,
                    h * 0.41,
                    h * 0.41,
                    w * 0.115,
                    0,
                    spin,
                    steer,
                )
            }
            for (const handle of [-0.19, 0.047]) {
                this.add(
                    'trim',
                    colors.silver,
                    l * handle,
                    h * 0.531,
                    side * w * 0.489,
                    0.133,
                    0.026,
                    0.024,
                )
            }
            this.add(
                'trim',
                colors.silver,
                -0.057 * l,
                0.627 * h,
                side * w * 0.45,
                0.505 * l,
                0.017,
                0.022,
            )
            this.add(
                'trim',
                paint,
                -0.079 * l,
                0.782 * h,
                side * w * 0.412,
                0.088,
                0.335 * h,
                0.028,
                -side * 0.28,
            )
            this.add('trim', dark, 0.164 * l, 0.649 * h, side * w * 0.472, 0.05, 0.038, 0.155)
            this.add('head', paint, 0.16 * l, 0.687 * h, side * w * 0.543, 0.152, 0.107, 0.211)
            this.add(
                'head',
                colors.steel,
                0.16 * l - 0.04,
                0.687 * h,
                side * w * 0.543,
                0.091,
                0.081,
                0.183,
            )
            this.add('trim', dark, 0, 0.207 * h, side * w * 0.479, l * 0.5, 0.04, 0.024)
            this.add(
                'lamp',
                e.brake_light ? red : lowBeam ? runningLight : colors.tail,
                -0.505 * l,
                0.47 * h,
                side * 0.3 * w,
                0.044,
                0.056,
                0.24 * w,
            )
            this.add(
                'lamp',
                lowBeam ? whiteLight : colors.headlight,
                0.496 * l,
                0.466 * h,
                side * 0.285 * w,
                0.042,
                0.052,
                0.25 * w,
            )
            if (e.reverse_light)
                this.add(
                    'lamp',
                    whiteLight,
                    -0.505 * l,
                    0.41 * h,
                    side * 0.27 * w,
                    0.046,
                    0.046,
                    0.13,
                )
            if (blink && (side === -1 ? e.left_blinker : e.right_blinker)) {
                for (const end of sides)
                    this.add(
                        'lamp',
                        amber,
                        end * 0.494 * l,
                        0.47 * h,
                        side * 0.432 * w,
                        0.096,
                        0.062,
                        0.113,
                    )
            }
        }
    }
    powered(e: EntitySnapshot, style: Style, travel: number, lowBeam: boolean, blink: boolean) {
        const { axle, radius, fit } = frames[style]
        const motor = motorcycle(e.vehicle_body)
        const paint = frameColor(e)
        this.add(style, neutral, 0, 0, 0, 1, 1, 1)
        const tail = -axle - 0.108
        const height = fit.seat.y + (style === 'sport' ? 0.09 : -0.034)
        for (const side of sides) {
            this.add(
                'wheel',
                neutral,
                side * axle,
                radius,
                0,
                radius * 2,
                radius * 2,
                motor ? 0.135 : 0.083,
                0,
                -travel / radius,
                side > 0 ? e.steering_angle : 0,
            )
            this.add(
                'trim',
                paint,
                -0.252,
                fit.seat.y - 0.154,
                side * 0.134,
                0.297,
                0.083,
                0.027,
                0,
                -0.16,
            )
            if (blink && (side < 0 ? e.left_blinker : e.right_blinker)) {
                this.add('lamp', amber, tail, height - 0.076, side * 0.15, 0.053, 0.038, 0.048)
                this.add('lamp', amber, 0.515, fit.hand.y - 0.075, side * 0.167, 0.05, 0.04, 0.036)
            }
        }
        this.add('lamp', e.brake_light ? red : colors.tail, tail, height, 0, 0.043, 0.052, 0.196)
        this.add(
            'lamp',
            lowBeam ? whiteLight : colors.headlight,
            style === 'sport' ? 0.691 : 0.608,
            fit.hand.y - 0.06,
            0,
            0.041,
            0.067,
            0.152,
        )
        if (e.rider?.kind === 'DeliveryBike') {
            this.add('trim', deliveryYellow, -0.614, 1.066, 0, 0.435, 0.41, 0.505)
            this.add('trim', dark, -0.614, 1.19, 0, 0.449, 0.036, 0.512)
            this.add('trim', colors.band, -0.835, 1.04, 0, 0.01, 0.038, 0.42)
        }
    }
    bikeDetails(e: EntitySnapshot) {
        if (e.rider?.kind === 'SharedBike') {
            this.add('trim', sharedBlue, 0.612, 0.776, 0, 0.28, 0.034, 0.365)
            for (const side of sides) {
                this.add('trim', dark, 0.612, 0.87, 0.18 * side, 0.28, 0.178, 0.014)
                this.add('trim', sharedBlue, 0.612 + side * 0.134, 0.87, 0, 0.012, 0.178, 0.36)
                this.add('trim', sharedBlue, -0.532, 0.606, side * 0.056, 0.38, 0.103, 0.02)
            }
        } else if (e.id % 2) {
            // Touring bicycle with a rear carrier and twin panniers.
            this.add('trim', dark, -0.54, 0.723, 0, 0.382, 0.027, 0.216)
            for (const side of sides) {
                this.add('trim', frameColor(e), -0.572, 0.586, side * 0.133, 0.302, 0.29, 0.132)
                this.add('trim', dark, -0.572, 0.686, side * 0.133, 0.312, 0.041, 0.143)
            }
        }
    }
    face(id: number, x: number, y: number, helmet = false) {
        const skin = skinTones[id % skinTones.length],
            hair = hairColors[id % hairColors.length]
        this.add('head', skin, x, y, 0, 0.194, 0.231, 0.166, 0, -0.15)
        if (!this.close) {
            this.add(
                'head',
                helmet ? colors.helmet : hair,
                x - 0.011,
                y + 0.063,
                0,
                0.222,
                0.153,
                0.194,
            )
            return
        }
        this.add('head', skin, x + 0.034, y - 0.047, 0, 0.121, 0.121, 0.139)
        this.add('head', skin, x + 0.089, y - 0.009, 0, 0.039, 0.061, 0.033, 0, 0.15)
        this.add('head', hair, x - 0.039, y + 0.015, 0, 0.137, 0.222, 0.179)
        this.add(
            'head',
            helmet ? colors.helmet : hair,
            x - 0.012,
            y + 0.066,
            0,
            helmet ? 0.262 : 0.206,
            helmet ? 0.161 : 0.124,
            helmet ? 0.214 : 0.183,
            0,
            -0.08,
        )
        for (const side of sides) {
            this.add('head', skin, x - 0.013, y - 0.009, 0.081 * side, 0.033, 0.054, 0.024)
            this.add('head', hair, x + 0.086, y + 0.02, 0.033 * side, 0.011, 0.009, 0.024)
        }
        if (helmet) this.add('head', dark, x + 0.047, y + 0.029, 0, 0.138, 0.043, 0.186)
        else if (id % 4 === 1)
            this.add('head', hair, x - 0.11, y - 0.039, 0, 0.093, 0.217, 0.105, 0, -0.19)
    }
    rider(
        e: EntitySnapshot,
        travel: number,
        { seat, hand, crank, lean }: Pick<BikeFit, 'seat' | 'hand' | 'crank' | 'lean'>,
    ) {
        const phase = (travel * 2 * Math.PI) / 3.7,
            shirt = coatColor(e.id)
        const x = seat.x + 0.065,
            y = seat.y + 0.025
        const angle = lean ?? -0.62
        const shoulder = x - 0.492 * Math.sin(angle),
            top = y + 0.492 * Math.cos(angle)
        this.add('head', dark, x - 0.028, y, 0, 0.255, 0.205, 0.35)
        this.add(
            'jacket',
            shirt,
            (x + shoulder) / 2,
            (y + top) / 2,
            0,
            0.269,
            0.568,
            0.419,
            0,
            angle,
        )
        const skin = skinTones[e.id % skinTones.length]
        this.add('limb', skin, shoulder + 0.033, top + 0.024, 0, 0.127, 0.15, 0.125, 0, -0.47)
        this.face(e.id, shoulder + 0.078, top + 0.145, true)
        const limb = (
            x1: number,
            y1: number,
            x2: number,
            y2: number,
            z: number,
            r: number,
            color: Color,
            endZ = z,
        ) => {
            const planar = Math.hypot(x2 - x1, y2 - y1)
            this.add(
                'limb',
                color,
                (x1 + x2) / 2,
                (y1 + y2) / 2,
                (z + endZ) / 2,
                r,
                Math.hypot(planar, endZ - z) + 0.033,
                r,
                Math.atan2(endZ - z, planar),
                -Math.atan2(x2 - x1, y2 - y1),
            )
        }
        for (const side of sides) {
            const stroke = lean === undefined ? 0.179 : 0
            const footX = crank.x + side * stroke * Math.cos(phase) - 0.042
            const footY = crank.y - side * stroke * Math.sin(phase) + 0.065
            const reach = Math.hypot(footX - x, y - footY)
            const bend = Math.sqrt(Math.max(0, 0.452 ** 2 - reach ** 2 * 0.25))
            const kneeX = (x + footX) / 2 + (bend * (y - footY)) / reach
            const kneeY = (y + footY) / 2 + (bend * (footX - x)) / reach
            limb(x, y, kneeX, kneeY, 0.113 * side, 0.157, dark)
            limb(kneeX, kneeY, footX, footY, 0.113 * side, 0.11, dark)
            this.add('head', tire, footX + 0.044, footY, 0.114 * side, 0.224, 0.09, 0.105)
            const elbow = shoulder - 0.024,
                mid = (top + hand.y) / 2 - 0.052,
                z = side * 0.164
            limb(shoulder, top, elbow, mid, z, 0.115, shirt)
            limb(elbow, mid, hand.x, hand.y, z, 0.085, skin, side * Math.abs(hand.z))
            this.add('head', dark, hand.x, hand.y, side * Math.abs(hand.z), 0.09, 0.1, 0.088)
        }
    }
    person(e: EntitySnapshot, travel: number) {
        if (e.kind === 'Cyclist') {
            const paint = frameColor(e)
            const a = (travel * 2 * Math.PI) / 3.7
            const tube = (
                x: number,
                y: number,
                endX: number,
                endY: number,
                z: number,
                r: number,
                color = paint,
            ) => {
                this.add(
                    'limb',
                    color,
                    (x + endX) / 2,
                    (y + endY) / 2,
                    z,
                    r,
                    Math.hypot(endX - x, endY - y) + 0.012,
                    r,
                    0,
                    Math.atan2(x - endX, endY - y),
                )
            }
            for (const side of sides) {
                this.add(
                    this.close ? 'tire' : 'rim',
                    this.close ? neutral : tire,
                    side * 0.53,
                    0.34,
                    0,
                    0.68,
                    0.68,
                    0.68,
                    0,
                    -travel / 0.34,
                )
                tube(-0.53, 0.34, -0.11, 0.74, side * 0.048, 0.026)
                tube(-0.53, 0.34, 0, 0.315, side * 0.048, 0.033)
                tube(0.53, 0.34, 0.375, 0.789, side * 0.047, 0.037)
                tube(
                    0,
                    0.315,
                    side * 0.179 * Math.cos(a),
                    0.315 - side * 0.179 * Math.sin(a),
                    side * 0.091,
                    0.031,
                    dark,
                )
                this.add(
                    'trim',
                    tire,
                    side * 0.179 * Math.cos(a),
                    0.315 - side * 0.179 * Math.sin(a),
                    side * 0.12,
                    0.081,
                    0.025,
                    0.106,
                )
                this.add('trim', dark, 0.44, 1.053, side * 0.257, 0.041, 0.043, 0.118)
            }
            tube(0, 0.315, -0.15, 0.91, 0, 0.048)
            tube(0, 0.315, 0.365, 0.827, 0, 0.059)
            tube(-0.107, 0.731, 0.365, 0.827, 0, 0.039)
            tube(0.384, 0.76, 0.343, 1.035, 0, 0.056)
            tube(0.343, 1.035, 0.44, 1.053, 0, 0.039, dark)
            this.add('trim', colors.steel, 0.44, 1.053, 0, 0.022, 0.025, 0.555)
            this.add('head', dark, -0.15, 0.905, 0, 0.275, 0.078, 0.176)
            this.add('lamp', colors.tail, -0.215, 0.783, 0, 0.03, 0.042, 0.066)
            this.rider(e, travel, basicBike)
            return
        }
        const h = e.height,
            skin = skinTones[e.id % skinTones.length]
        const shirt = coatColor(e.id),
            pants = e.id % 3 === 0 ? colors.denim : dark
        const run = MathUtils.smoothstep(e.speed, 1.78, 3.6)
        const length = h * 0.79
        const phase = (travel * 2 * Math.PI) / length
        const amplitude = MathUtils.smoothstep(Math.abs(e.speed), 0.03, 0.24)
        const hip = h * (0.506 - 0.012 * amplitude * Math.cos(phase * 2))
        const lean = 0.035 + run * 0.26
        const shoulderX = lean * h * 0.29,
            shoulderY = hip + h * 0.265
        this.add('head', pants, 0, hip, 0, 0.242, 0.211, 0.344)
        this.add(
            'jacket',
            shirt,
            shoulderX * 0.5,
            hip + h * 0.137,
            0,
            h * 0.157,
            h * 0.36,
            h * 0.241,
            0,
            -lean,
        )
        this.add('limb', skin, shoulderX, hip + h * 0.328, 0, 0.133, 0.154, 0.121, 0, -lean)
        this.face(e.id, shoulderX + 0.027, hip + h * 0.41)
        if (e.backpack || e.id % 3 === 1) {
            this.add(
                'head',
                e.backpack ? packTint.setHex(packColor(e.id)) : dark,
                shoulderX * 0.4 - 0.154,
                hip + h * 0.163,
                0,
                0.167,
                e.backpack === 'Daypack' ? 0.338 : 0.414,
                0.346,
                0,
                -lean,
            )
            for (const side of sides)
                this.add(
                    'trim',
                    dark,
                    shoulderX * 0.5 + 0.112,
                    hip + h * 0.193,
                    side * 0.119,
                    0.023,
                    0.281,
                    0.039,
                    0,
                    -lean,
                )
        }
        for (const side of sides) {
            const z = side * 0.091
            const cycle = (travel / length + (side < 0 ? 0.5 : 0)) % 1
            const flight = Math.max(0, cycle * 2 - 1)
            const footX =
                amplitude *
                length *
                (cycle <= 0.5 ? 0.25 - cycle : -0.25 + 0.5 * MathUtils.smoothstep(flight, 0, 1))
            const footY = 0.056 + (0.127 + 0.16 * run) * amplitude * Math.sin(Math.PI * flight)
            const knee =
                footX * 0.5 + 0.024 + amplitude * (0.066 + 0.146 * Math.sin(Math.PI * flight))
            const mid = (hip + footY) * 0.5
            this.add(
                'limb',
                pants,
                knee * 0.5,
                (hip + mid) * 0.5,
                z,
                0.168,
                Math.hypot(knee, hip - mid) + 0.049,
                0.163,
                0,
                Math.atan2(knee, hip - mid),
            )
            this.add(
                'limb',
                pants,
                (knee + footX) * 0.5,
                (mid + footY) * 0.5,
                z,
                0.13,
                Math.hypot(footX - knee, mid - footY) + 0.042,
                0.124,
                0,
                Math.atan2(footX - knee, mid - footY),
            )
            this.add('head', tire, footX + 0.047, footY, z, 0.254, 0.111, 0.117)
            this.add('head', colors.silver, footX + 0.049, footY - 0.037, z, 0.25, 0.034, 0.119)
            const angle = -Math.cos(cycle * 2 * Math.PI) * amplitude * (0.42 + 0.35 * run) - 0.13
            const elbowX = shoulderX + Math.sin(angle) * h * 0.174,
                elbowY = shoulderY - Math.cos(angle) * h * 0.174
            const bend = angle + 0.29 + 0.94 * run
            const handX = elbowX + Math.sin(bend) * h * 0.164,
                handY = elbowY - Math.cos(bend) * h * 0.164
            const arm = side * h * 0.12
            this.add(
                'limb',
                shirt,
                (shoulderX + elbowX) / 2,
                (shoulderY + elbowY) / 2,
                arm,
                0.123,
                h * 0.174 + 0.052,
                0.114,
                0,
                angle,
            )
            this.add(
                'limb',
                shirt,
                (elbowX + handX) / 2,
                (elbowY + handY) / 2,
                arm,
                0.096,
                h * 0.164 + 0.026,
                0.097,
                0,
                bend,
            )
            this.add('head', skin, handX, handY, arm, 0.083, 0.148, 0.075, 0, bend)
        }
    }
    hazard(h: RoadHazard) {
        const { length: l, width: w, height: y } = h
        switch (h.kind) {
            case 'Cone':
                this.add('cone', colors.cone, 0, y * 0.5, 0, l, y, w)
                this.add('cylinder', colors.band, 0, y * 0.56, 0, l * 0.61, y * 0.19, w * 0.61)
                this.add('trim', dark, 0, 0.035, 0, l, 0.07, w)
                break
            case 'Debris':
                this.add('rubble', colors.debris, 0, y * 0.45, 0, l, y, w)
                break
            case 'Pothole':
                this.add('cylinder', colors.pothole, 0, 0.012, 0, l, 0.015, w)
                break
            case 'FallenCargo':
                this.add('trim', colors.cargo, 0, y * 0.5, 0, l, y, w)
                for (const s of sides)
                    this.add('trim', dark, l * 0.28 * s, y * 0.5, 0, l * 0.055, y * 1.01, w * 1.01)
        }
    }
}

const whiteLight = new Color(4, 4.4, 5)
const simpleLamp = new Vector3(0.5, 0.466, 0.285)
const runningLight = new Color(1.3, 0.002, 0.001)

// Keep a fixed light budget even in heavy traffic. Both beams illuminate the
// road and other actors. Distant cars retain their luminous lenses.
function lowBeams() {
    // Right-hand traffic. Project two lobes below a dipped cutoff, flat
    // towards opposing traffic and rising at the verge. Coordinates are
    // tangent slopes, shared with the spotlight's projection matrix.
    const resolution = 256,
        aperture = 0.64
    const pixels = new Uint8Array(resolution * resolution * 4)
    for (let y = 0; y < resolution; y++)
        for (let x = 0; x < resolution; x++) {
            const u = (((x + 0.5) * 2) / resolution - 1) * Math.tan(aperture)
            const v = (((y + 0.5) * 2) / resolution - 1) * Math.tan(aperture)
            const cutoff = 0.032 + Math.min(0.046, Math.max(0, u) * 0.24)
            const mask = 1 - MathUtils.smoothstep(cutoff - 0.013, cutoff + 0.009, v)
            const beam = Math.exp(-(((u - 0.035) / 0.205) ** 2 + ((v - 0.008) / 0.044) ** 2))
            const verge = Math.exp(-(((u - 0.093) / 0.49) ** 2 + ((v + 0.033) / 0.134) ** 2))
            const power = Math.round(255 * mask * (0.78 * beam + 0.22 * verge))
            pixels.set([power, power, power, 255], (y * resolution + x) * 4)
        }
    const profile = new DataTexture(pixels, resolution, resolution)
    profile.minFilter = profile.magFilter = LinearFilter
    profile.needsUpdate = true
    const cars = [0, 1].map(() => ({
        distance: Infinity,
        pose: new Matrix4(),
        front: 0,
        width: 0,
        height: 0,
        lights: sides.map(() => {
            const lamp = new SpotLight(0xfff4dd, 0, 57, aperture, 0.86, 1.65)
            lamp.map = profile
            return lamp
        }),
    }))
    return {
        dispose() {
            profile.dispose()
            for (const car of cars) for (const lamp of car.lights) lamp.dispose()
        },
        nodes: cars.flatMap((c) => c.lights.flatMap((light) => [light, light.target])),
        reset() {
            for (const c of cars) {
                c.distance = Infinity
                for (const light of c.lights) light.intensity = 0
            }
        },
        add(
            root: Object3D,
            length: number,
            width: number,
            height: number,
            distance: number,
            origin = simpleLamp,
        ) {
            if (distance > 60 * 60) return
            const c = cars[0].distance > cars[1].distance ? cars[0] : cars[1]
            if (distance >= c.distance) return
            c.pose.copy(root.matrix)
            c.distance = distance
            c.front = length * origin.x + 0.035
            c.width = width * origin.z
            c.height = height * origin.y
        },
        aim() {
            for (const c of cars) {
                if (!Number.isFinite(c.distance)) continue
                for (let i = 0; i < 2; i++) {
                    const lamp = c.lights[i]
                    const z = sides[i] * c.width
                    lamp.position.set(c.front, c.height, z).applyMatrix4(c.pose)
                    lamp.target.position
                        .set(c.front + 16, c.height - 0.736, z * 1.32)
                        .applyMatrix4(c.pose)
                    lamp.intensity = 315 * Math.min(1, (3600 - c.distance) / 1800)
                }
            }
        },
    }
}

export function DynamicActors({
    network,
    views,
    parking,
    hiddenBody,
    center,
    active,
    preparing,
    onPrepared,
    reflections,
}: {
    network: NetworkView
    views: StreetVisibility
    parking: React.RefObject<ParkedVehicles | undefined>
    hiddenBody: React.RefObject<Object3D | undefined>
    center: Vector3
    active: boolean
    preparing: boolean
    onPrepared?: () => void
    reflections?: WetLights
}) {
    const folder = useActorFolder((s) => s.folder)
    const projectId = useUI((s) => s.projectId)
    const quality = usePreferences((s) => s.modelQuality)
    const carlaCars = usePreferences((s) => s.modelQuality === 'bundled' && s.carlaCars)
    const detailedVehicle = usePreferences((s) => s.detailedVehicle)
    const detailScope = usePreferences((s) => s.detailScope)
    const running = useUI((s) => s.mode === 'drive' || s.mode === 'simulate')
    // Start lazily, then keep the decoded templates for this project. begin()
    // drops per-run occupants and skeletons independently of the library.
    const [libraryRequested, requestLibrary] = useState(running)
    useEffect(() => {
        if (running) requestLibrary(true)
    }, [running])
    const enabled = libraryRequested || running
    const [models, setModels] = useState<ModelLibrary>()
    const staged = useRef(false)
    useEffect(() => {
        staged.current = false
        if (quality === 'geometry' || !enabled) {
            setModels(undefined)
            return
        }
        const library = new ModelLibrary(folder, projectId)
        parking.current = library.parking
        setModels(library)
        void library.start(quality === 'bundled')
        return () => {
            parking.current = undefined
            library.dispose()
        }
    }, [quality, enabled, folder, projectId, parking])
    const spray = useMemo(tireSpray, [])
    useEffect(() => () => spray.dispose(), [spray])
    const beams = useMemo(lowBeams, [])
    useEffect(() => () => beams.dispose(), [beams])
    const actors = useMemo(() => new Actors(), [])
    const lift = useMemo(() => sidewalkHeight(network, center), [network, center])
    const nearby = useMemo(() => new NearbyCars(), [])
    const destination = useMemo(() => new Vector3(), [])
    const forward = useMemo(() => new Vector3(), [])
    const relative = useMemo(() => new Vector3(), [])
    const [limit, setLimit] = useState(128)
    const requested = useRef(limit)
    const refs = useMemo(
        () => keys.map((key) => (mesh: InstancedMesh | null) => actors.bind(key, mesh)),
        [actors],
    )
    useFrame(({ camera }) => {
        if (!active && !preparing) return
        // While the map is still on screen, a prepared cast can sleep until
        // street mode requests an up-to-date frame for shader compilation.
        if (!active && staged.current && !useCamera.getState().street) return
        const mode = useUI.getState().mode
        const sample =
            mode === 'simulate' || mode === 'drive' ? sampleForRender() : undefined
        for (const m of actors.meshes.values()) m.count = 0
        beams.reset()
        reflections?.reset(camera)
        models?.begin(sample?.to.run_id, carlaCars)
        if (!sample) {
            spray.mesh.visible = false
            hiddenBody.current = undefined
            models?.end()
            onPrepared?.()
            return
        }
        const { from, to, alpha } = sample
        const { entities, hazards, active_contacts } = to.snapshot
        const boarding = boardings(to)
        const count = entities.length + (boarding?.length ?? 0)
        if (count + hazards.length > requested.current) {
            requested.current = 2 ** Math.ceil(Math.log2(count + hazards.length))
            setLimit(requested.current)
        }
        const selection = useUI.getState().entityId
        const view = useCamera.getState().view
        const tracked =
            view === 'hood' || view === 'chase' ? observedActor(to, selection) : undefined
        const focus = tracked?.id ?? selection ?? to.ego_entity_id
        // During a flight, choose meshes for the landing point. Lighting and
        // spray still use the real eye throughout the approach.
        const target =
            tracked ??
            (preparing && usePreparation.getState().preload ? observedActor(to, selection) : undefined)
        if (target) {
            const { position, yaw, pitch } = target.pose
            const light = target.kind === 'Pedestrian' || target.kind === 'Cyclist' || motorcycle(target.vehicle_body)
            toThree(position, relative).sub(center)
            followEye(destination, forward, relative, yaw, pitch, view === 'hood', light, target)
        } else {
            destination.copy(camera.position)
            camera.getWorldDirection(forward)
        }
        const driving = view === 'hood' || view === 'chase'
        const reach = views.carReach(driving)
        const flying = target && camera.position.distanceToSquared(destination) > 55 ** 2
        nearby.begin(
            to.run_id,
            detailedVehicle ? detailScope : 'off',
            mode === 'drive',
            usePreferences.getState().lighting,
            { position: destination, forward, velocity: target?.linear_velocity, time: sample.time },
        )

        const time = sample.time
        spray.begin(time)
        const blink = indicatorLit(time)
        const lowBeam = lowBeamsOn()
        const egoCar = entities.find((e) => e.id === to.ego_entity_id)
        const ego = egoCar?.pose.position
        models?.pinCar(egoCar, detailedVehicle)
        if (focus != null && focus !== egoCar?.id && (tracked || mode === 'drive'))
            models?.pinCar(tracked ?? entities.find((e) => e.id === focus), detailedVehicle)
        let hiddenCar: number | undefined
        const previous = from.snapshot.entities
        let i = 0
        const root = actors.root
        for (let k = 0; k < count; k++) {
            // Draw the same rig once, including the brief continuation inside
            // the bus. Keep indices into the original frame and recorder intact.
            const entry = k >= entities.length
                ? boardingPose(boarding![k - entities.length], time)
                : undefined
            const e = entry?.actor ?? entities[k]
            if (!entry && e.pickup?.boarding != null && boarding?.some(b => b.passenger.id === e.id))
                continue
            while (i < previous.length && previous[i].id < e.id) i++
            const a = !entry && previous[i]?.id === e.id ? previous[i] : e
            const pose = interpolate(a, e, sample, center, root.position)
            const distance2 = root.position.distanceToSquared(camera.position)
            // A vehicle about to enter the view on a bend can share a template
            // with the whole fleet. Do this before rejecting off-screen actors.
            if (
                active && !preparing && !flying && models && e !== egoCar && e.id !== focus &&
                e.kind.endsWith('Vehicle') && !poweredStyle(e)
            ) {
                const score = nearby.preloadScore(distance2, root.position, e.linear_velocity)
                if (Number.isFinite(score)) models.warmCar(e, score)
            }
            // Keep nearby shadow casters and headlight sources, and warm
            // the destination during a camera flight. Off-screen actors
            // remain in simulation, with no per-frame pose or mesh work.
            if (
                active && !preparing && distance2 > 60 ** 2 &&
                e !== tracked && e.id !== focus && e !== egoCar &&
                (!flying || root.position.distanceToSquared(destination) > 155 ** 2) &&
                !views.sees(root.position, 8 + e.height +
                    ('Rectangle' in e.footprint ? e.footprint.Rectangle.length : 0))
            ) continue
            if (e.pedestrian_behavior) root.position.y += lift(root.position, a, e, alpha)
            toEuler(pose, root.rotation)
            root.updateMatrix()
            actors.id = e.id
            const modelDistanceSq = root.position.distanceToSquared(destination)
            actors.close = modelDistanceSq < 38 ** 2
            const style = poweredStyle(e)
            if (distance2 < 145 ** 2) {
                // The actor transform already follows road grade, bank and curb height.
                if ('Rectangle' in e.footprint) {
                    const { length, width } = e.footprint.Rectangle
                    if (style || e.kind === 'Cyclist')
                        actors.add('shade', groundShade, 0, 0.018, 0, length * 1.25, 1, 0.56)
                    else
                        actors.add('shade', groundShade, 0, 0.018, 0, length + 0.94, 1, width + 0.83)
                } else if (distance2 >= 42 ** 2) {
                    actors.add('shade', groundShade, 0, 0.033, 0, 0.74, 1, 0.58)
                }
            }
            if ('Rectangle' in e.footprint && e.kind !== 'Cyclist' && !style) {
                // Use the forward eye for high detail. Mirrors retain the
                // ordinary model and lamps at their lower screen resolution.
                if (
                    e.id !== focus && e !== egoCar && nearby.accepts(modelDistanceSq) &&
                    models?.canUpgrade(e) &&
                    (preparing
                        ? relative.subVectors(root.position, destination).dot(forward) > 0.5 * Math.sqrt(modelDistanceSq)
                        : views.inFront(root.position, 0.65 * e.footprint.Rectangle.length))
                ) nearby.consider(e.id, modelDistanceSq, root.position, e.linear_velocity)
                if (distance2 < 48 ** 2) spray.emit(
                    root,
                    e.id,
                    e.speed,
                    e.footprint.Rectangle.length,
                    e.footprint.Rectangle.width,
                )
            }
            const b = entry?.travel ?? recorder.phase(to, k) ?? 0
            const start = a === e ? b : (recorder.phase(from, i) ?? b)
            const travel = start + (b - start) * alpha
            const detailed =
                models?.show(
                    e,
                    root,
                    travel,
                    a.steering_angle + (e.steering_angle - a.steering_angle) * alpha,
                    time,
                    modelDistanceSq,
                    lowBeam,
                    blink,
                    !!ego &&
                        (ego.x - e.pose.position.x) ** 2 + (ego.y - e.pose.position.y) ** 2 <=
                            25 ** 2,
                    detailedVehicle && (e.id === focus || nearby.has(e.id)),
                    views.rearActive && !views.inFront(root.position, 8) ? 36 : reach,
                    detailedVehicle && (detailScope === 'nearby' || (detailScope === 'drive' && mode === 'drive')),
                ) ?? false
            if (distance2 < 42 ** 2) {
                if (detailed)
                    models?.contacts(e.id, e.kind === 'Pedestrian' ? actors.shoe : actors.tireContact)
                else if (e.kind === 'Pedestrian') actors.shoe(0, 0, 0.74, 0.58)
            }
            // The eye is inside the car. Keep its light sources, but never draw
            // the exterior shell, driver or selection ring through the windscreen.
            if (
                e === tracked &&
                'Rectangle' in e.footprint &&
                e.kind !== 'Cyclist' && !style &&
                // Hide the body when the moving eye reaches it, in either direction.
                distance2 < Math.max(3, e.footprint.Rectangle.length * 0.7) ** 2
            ) {
                hiddenCar = e.id
                const { length, width } = e.footprint.Rectangle
                if (lowBeam)
                    beams.add(root, length, width, e.height, 0, models?.fixtures(e.id)?.origin)
                continue
            }
            if (!detailed && !style && e.kind.endsWith('Vehicle') && models?.silhouette(e, root)) {
                actors.distantLights(e, blink, lowBeam)
            } else if (!detailed && modelDistanceSq > 180 ** 2 && e.id !== focus) {
                actors.far(e, travel, blink, lowBeam, models?.livery(e))
            } else if (style) {
                actors.powered(e,style,travel,lowBeam,blink)
                if (!detailed || models?.bikeFit(e.id)) actors.rider(e,travel,frames[style].fit)
            } else if (e.kind === 'Cyclist' || e.kind === 'Pedestrian') {
                const bike = detailed && models?.bikeFit(e.id)
                if (e.rider) actors.bikeDetails(e)
                if (bike) actors.rider(e, travel, bike)
                else if (!detailed) actors.person(e, travel)
            } else if (!detailed)
                actors.car(
                    e,
                    blink,
                    travel,
                    a.steering_angle + (e.steering_angle - a.steering_angle) * alpha,
                    lowBeam,
                    models?.livery(e),
                )
            if ('Rectangle' in e.footprint && e.kind !== 'Cyclist' && distance2 < 60 ** 2) {
                const { length, width } = e.footprint.Rectangle
                const lamps = models?.fixtures(e.id)
                if (distance2 < 48 ** 2)
                    reflections?.offer(
                        root,
                        camera.position,
                        length,
                        width,
                        e.height,
                        e.brake_light,
                        lowBeam,
                        lamps?.origin,
                        lamps?.rear,
                    )
                if (lowBeam)
                    beams.add(
                        root,
                        length,
                        width,
                        e.height,
                        tracked === e ? 0 : distance2,
                        lamps?.origin,
                    )
            }
            const hit = hasContact(active_contacts, e.id)
            if (
                !entry && afterCrash?.run !== to.run_id &&
                (hit || (!tracked && (selection === e.id || e.kind === 'EgoVehicle')))
            ) {
                const size = 'Circle' in e.footprint ? 0.72 : e.footprint.Rectangle.length * 0.64
                actors.add(
                    'halo',
                    hit ? alert : selection === e.id ? selected : colors.egoRing,
                    0,
                    0.085,
                    0,
                    size,
                    size,
                    1,
                    -Math.PI / 2,
                )
            }
        }

        spray.finish()
        if (preparing) spray.mesh.visible = true
        beams.aim()
        const stable = nearby.finish()
        staged.current = (quality === 'geometry' || !!models?.primed) && stable
        if (staged.current) onPrepared?.()
        hiddenBody.current = models?.end(hiddenCar)
        for (const h of hazards) {
            actors.id = 0
            toThree(h.pose.position, root.position).sub(center)
            toEuler(h.pose, root.rotation)
            root.updateMatrix()
            actors.hazard(h)
            if (hasContact(active_contacts, h.id))
                actors.add('halo', alert, 0, 0.1, 0, 1, 1, 1, -Math.PI / 2)
        }
        for (const m of actors.meshes.values()) if (m.count) publishBatch(m)
    })
    return (
        <>
            <primitive object={spray.mesh} dispose={null} />
            {beams.nodes.map((node) => (
                <primitive key={node.uuid} object={node} />
            ))}
            {models && (
                <primitive
                    object={models.group}
                    dispose={null}
                    onClick={(event: ThreeEvent<MouseEvent>) => {
                        const id = event.object.userData.actor ?? event.object.userData.actors?.[event.instanceId ?? -1]
                        if (!useCamera.getState().street || event.delta > 4 || !id)
                            return
                        event.stopPropagation()
                        selectEntity(id, event.nativeEvent.detail)
                    }}
                />
            )}
            {keys.map((key, i) => (
                <instancedMesh
                    key={key}
                    name={key}
                    ref={refs[i]}
                    frustumCulled={false}
                    args={[undefined, undefined, limit * capacity[key]]}
                    receiveShadow={key !== 'halo' && key !== 'lamp' && key !== 'shade'}
                    castShadow={key !== 'halo' && key !== 'lamp' && key !== 'shade' && !key.startsWith('distant')}
                    onClick={(event) => {
                        const id = actors.ids.get(key)?.[event.instanceId ?? -1]
                        if (!useCamera.getState().street || !id || event.delta > 4) return
                        event.stopPropagation()
                        selectEntity(id, event.nativeEvent.detail)
                    }}
                >
                    {parts[key]}
                    {key === 'shade' ? (
                        <meshBasicMaterial vertexColors transparent depthWrite={false} />
                    ) : key === 'lamp' || key === 'halo' ? (
                        <meshBasicMaterial side={DoubleSide} toneMapped={false} />
                    ) : (
                        <meshStandardMaterial
                            vertexColors={key === 'wheel' || key === 'tire' || key in chassis}
                            roughness={key === 'cabin' ? 0.13 : key === 'body' ? 0.265 : 0.59}
                            metalness={key === 'body' ? 0.36 : key === 'cabin' ? 0.49 : 0.08}
                        />
                    )}
                </instancedMesh>
            ))}
        </>
    )
}
