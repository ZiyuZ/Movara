import { CylinderGeometry, PlaneGeometry } from 'three'
import type { TrafficSign } from '@/generated'

// Local +Z is the printed side. The 91 mm post, two saddle clamps,
// aluminium tray and printed plane have distinct mounting depths.
export const signMount = {
    postDiameter: 0.091,
    bracketCenter: 0.078,
    bracketDepth: 0.09,
    trayCenter: 0.135,
    trayDepth: 0.036,
    print: 0.165,
}

export function signProfile(face: TrafficSign) {
    const sides =
        face.kind === 'stop'
            ? 8
            : face.kind === 'yield'
              ? 3
              : face.kind === 'parking' || face.kind === 'pedestrian_crossing'
                ? 4
                : 64
    const radius = sides === 3 ? 0.66 : 0.51
    const key = face.kind === 'speed_limit' ? face.kind + Math.round(face.mps * 3.6) : face.kind
    return {
        sides,
        diameter: 2 * radius,
        backing: (radius + 0.012) * (sides === 4 ? Math.SQRT2 : 1),
        key,
    }
}

// Immutable, application-wide geometry. Instance transforms carry size,
// position and heading. Only the front material depends on the artwork.
export const signPrint = new PlaneGeometry()
const trays = new Map<number, CylinderGeometry>()
export function signTray(sides: number) {
    let geometry = trays.get(sides)
    if (!geometry) {
        const start = sides === 8 || sides === 4 ? Math.PI / sides : 0
        geometry = new CylinderGeometry(1, 1, signMount.trayDepth, sides, 1, false, start)
        geometry.rotateX(Math.PI / 2)
        trays.set(sides, geometry)
    }
    return geometry
}
