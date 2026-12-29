import {
    type Object3D,
    BufferGeometry,
    Color,
    DoubleSide,
    Float32BufferAttribute,
    Group,
    Mesh,
    MeshBasicMaterial,
    MeshStandardMaterial,
    SphereGeometry,
    TorusGeometry,
    Vector3,
} from 'three'
import { mergeGeometries } from 'three/addons/utils/BufferGeometryUtils.js'

import type { Strip, Fit } from './carCatalog'
import type { EntitySnapshot } from '@/generated'

function lens(strip: Strip, side: number) {
    const [a, b, y0, y1, height, ...depths] = strip
    const positions: number[] = [],
        colors: number[] = [],
        indices: number[] = []
    // A narrow luminous core and a softer reflector inside the calibrated shell.
    const rows = [0, 0.16, 0.38, 0.62, 0.84, 1]
    const profile = [0.055, 0.29, 1, 1, 0.29, 0.055]
    for (let i = 0; i <= 4; i++) {
        const t = i / 4
        const end = i === 0 || i === 4
        const lo = depths[2 * i],
            hi = depths[2 * i + 1]
        for (const [j, r] of rows.entries()) {
            const v = 0.5 + (r - 0.5) * (end ? 0.64 : 1)
            positions.push(
                lo + (hi - lo) * v + Math.sign(lo) * 0.006,
                y0 + (y1 - y0) * t + (v - 0.5) * height,
                side * (a + (b - a) * t),
            )
            const k = profile[j] * (end ? 0.44 : 1)
            colors.push(k, k, k)
            const n = i * rows.length + j,
                prev = n - rows.length
            if (i && j) indices.push(prev - 1, prev, n, prev - 1, n, n - 1)
        }
    }
    const geometry = new BufferGeometry()
    geometry.setAttribute('position', new Float32BufferAttribute(positions, 3))
    geometry.setAttribute('color', new Float32BufferAttribute(colors, 3))
    geometry.setIndex(indices)
    return geometry
}

// A single vertex-coloured mesh shared by every instance of a car type.
function occupant() {
    const parts: BufferGeometry[] = []
    function add(g: BufferGeometry, paint: string) {
        const c = new Color(paint)
        const colors = new Float32Array(g.attributes.position.count * 3)
        for (let i = 0; i < colors.length; i += 3) c.toArray(colors, i)
        g.setAttribute('color', new Float32BufferAttribute(colors, 3))
        parts.push(g)
    }
    const skin = '#c28d68',
        coat = '#435466',
        dark = '#252326'
    function part(
        paint: string,
        x: number,
        y: number,
        z: number,
        w: number,
        h: number,
        d: number,
        tilt = 0,
    ) {
        add(new SphereGeometry(1, 12, 9).scale(w, h, d).rotateZ(tilt).translate(x, y, z), paint)
    }
    part(coat, -0.04, -0.42, 0, 0.137, 0.32, 0.213, -0.14)
    part(skin, -0.018, -0.116, 0, 0.065, 0.1, 0.064)
    part(skin, 0.01, 0.004, 0, 0.106, 0.127, 0.092)
    part(dark, -0.018, 0.061, 0, 0.107, 0.089, 0.1)
    part(dark, -0.069, 0.014, 0, 0.054, 0.1, 0.087)
    part(skin, 0.112, -0.005, 0, 0.021, 0.026, 0.016)
    for (const s of [-1, 1]) {
        part(skin, -0.008, -0.01, 0.091 * s, 0.018, 0.028, 0.013)
        part(dark, 0.105, 0.022, 0.037 * s, 0.006, 0.005, 0.013)
        part(coat, 0.046, -0.313, 0.183 * s, 0.059, 0.164, 0.059, 0.49)
        part(coat, 0.227, -0.334, 0.175 * s, 0.051, 0.157, 0.052, -1.13)
        part(skin, 0.36, -0.28, 0.166 * s, 0.059, 0.046, 0.045)
    }
    const geometry = mergeGeometries(parts)
    for (const p of parts) p.dispose()
    return new Mesh(geometry, new MeshStandardMaterial({ vertexColors: true, roughness: 0.84 }))
}
// Resolve the fixture slots once on import. SkeletonUtils copies the group
// hierarchy in order and shares geometry/materials with the template.
export function fitCar(
    scene: Group,
    fit: Fit | undefined,
    center: Vector3,
    size: Vector3,
    glass?: Map<string, BufferGeometry>,
) {
    const slot = scene.children.length
    const group = new Group()
    if (fit) group.position.copy(center)
    const seat = scene.getObjectByName('DriverSeat')
    const driver = occupant()
    driver.name = 'MovaraDriver'
    if (fit) driver.position.set(...fit.seat)
    else driver.position.copy(seat!.position)
    group.add(driver)
    const separateTail = !!scene.getObjectByName('Tail')
    if (!glass && !seat?.userData.steeringWheel) {
        const wheel = new Mesh(
            new TorusGeometry(0.17, 0.016, 6, 32).rotateY(1.26).translate(0.37, -0.3, 0),
            new MeshStandardMaterial({ color: '#252326' }),
        )
        wheel.position.copy(driver.position)
        group.add(wheel)
    }
    // Bundled meshes have pre-cut lens sections. Imported cars use their
    // measured shell profiles for the lamp channels.
    function panel(name: string) {
        const original = glass?.get(name)
        if (original) return original
        const mesh = scene.getObjectByName(name)
        if (!(mesh instanceof Mesh)) throw Error('Missing lens: ' + name)
        return mesh.geometry as BufferGeometry
    }
    function lamp(name: string, color: Color, panels?: BufferGeometry[]) {
        const mesh = new Mesh(
            panels ? mergeGeometries(panels) : panel(name),
            new MeshBasicMaterial({
                color,
                vertexColors: !!panels,
                side: DoubleSide,
                polygonOffset: true,
                polygonOffsetFactor: -1,
                polygonOffsetUnits: -1,
            }),
        )
        panels?.forEach((g) => g.dispose())
        mesh.name = name
        mesh.visible = false
        group.add(mesh)
        return group.children.length - 1
    }
    const pair = (strip?: Strip) => strip && [-1, 1].map((side) => lens(strip, side))
    const brake = lamp('Brake', new Color(5.4, 0.004, 0.002), pair(fit?.brake))
    const tail = lamp(
        separateTail ? 'Tail' : 'Brake',
        new Color(1.3, 0.002, 0.001),
        pair(fit?.brake),
    )
    const reverse = lamp('Reverse', new Color(3.3, 3.5, 3.8), pair(fit?.reverse))
    const beam = lamp('LowBeam', new Color(7, 8, 9.5), pair(fit?.beam))
    const [left, right] = [-1, 1].map((side) =>
        lamp(
            side < 0 ? 'LeftSignal' : 'RightSignal',
            new Color(8, 1.65, 0.012),
            fit && [lens(fit.turn, side), lens(fit.frontTurn, side)],
        ),
    )
    const stop =
        !fit && scene.getObjectByName('Stop') ? lamp('Stop', new Color(4, 0.004, 0.001)) : undefined
    scene.add(group)
    // Use the middle lens section in normalized vehicle coordinates.
    function centerOf(strip: Strip) {
        const [inner, outer, y0, y1] = strip
        return new Vector3(
            (strip[9] + strip[10]) / 2,
            (y0 + y1 + size.y) / 2,
            (inner + outer) / 2,
        ).divide(size)
    }
    function midpoint(name: string) {
        const geometry = panel(name)
        geometry.computeBoundingBox()
        const bounds = geometry.boundingBox!
        let inner = Infinity
        const positions = geometry.getAttribute('position')
        for (let i = 0; i < positions.count; i++)
            inner = Math.min(inner, Math.abs(positions.getZ(i)))
        const mid = bounds.getCenter(new Vector3()).sub(center)
        mid.y += size.y / 2
        mid.z = (bounds.max.z + inner) / 2
        return mid.divide(size)
    }
    const origin = fit ? centerOf(fit.beam) : midpoint('LowBeam'),
        rear = fit ? centerOf(fit.brake) : midpoint('Brake')
    function bind(body: Object3D) {
        const lamps = body.children[slot].children
        // The bundled models have physical lens meshes. Draw either the dark
        // lens or the lit one, never two coplanar faces at the same depth.
        const covers =
            fit || glass
                ? []
                : body.children.slice(0, slot).flatMap((mesh) => {
                      const lit = lamps.find((lamp) => lamp.name && lamp.name === mesh.name)
                      return lit ? [{ mesh, lit }] : []
                  })
        return (e: EntitySnapshot, lowBeam: boolean, blink: boolean) => {
            if (stop !== undefined) lamps[stop].visible = e.brake_light
            lamps[brake].visible = e.brake_light
            lamps[tail].visible = lowBeam && (separateTail || !e.brake_light)
            lamps[reverse].visible = e.reverse_light
            lamps[beam].visible = lowBeam
            lamps[left].visible = blink && e.left_blinker
            lamps[right].visible = blink && e.right_blinker
            for (const { mesh, lit } of covers) mesh.visible = !lit.visible
        }
    }
    return { origin, rear, bind, driver: (body: Object3D) => body.children[slot].children[0] }
}
