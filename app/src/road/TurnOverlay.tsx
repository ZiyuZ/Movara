import { useMemo } from 'react'
import { CatmullRomCurve3, Quaternion, Vector3 } from 'three'
import { toThree } from '@/lib/coords'
import { movementColor, useSignalPreview } from '@/traffic/signalPreview'
import type { TurnOption } from '@/generated'

function Arc({ turn, center, color }: { turn: TurnOption; center: Vector3; color: string }) {
    const [curve, at, orientation] = useMemo(() => {
        const curve = new CatmullRomCurve3(turn.path.map((p) => toThree(p).sub(center)))
        const at = curve.getPointAt(0.7)
        const rotation = new Quaternion().setFromUnitVectors(
            new Vector3(0, 1, 0),
            curve.getTangentAt(0.7),
        )
        return [curve, at, rotation] as const
    }, [turn, center])
    return (
        <>
            <mesh renderOrder={78}>
                <tubeGeometry args={[curve, 24, 0.2, 5, false]} />
                <meshBasicMaterial color={color} transparent depthTest={false} depthWrite={false} />
            </mesh>
            <mesh renderOrder={79} position={at} quaternion={orientation}>
                <coneGeometry args={[0.75, 1.8, 8]} />
                <meshBasicMaterial color={color} transparent depthTest={false} depthWrite={false} />
            </mesh>
        </>
    )
}
export function TurnOverlay({ center }: { center: Vector3 }) {
    const { lights, turns, highlight, pair } = useSignalPreview()
    const phase = lights?.junction_signals[0]
    if (highlight && highlight.path.length > 1)
        return (
            <Arc
                center={center}
                turn={highlight}
                color={highlight.allowed ? '#22dcff' : '#ff4858'}
            />
        )
    if (!phase) return null
    if (pair)
        return pair.map((turn, i) => (
            <Arc key={i} center={center} turn={turn} color={i ? '#ff9455' : '#23b9eb'} />
        ))
    return turns?.map((turn, index) => {
        const lamp = movementColor(turn, phase)
        if (!lamp || lamp === 'Red' || turn.path.length < 2) return null
        return (
            <Arc
                key={index}
                center={center}
                turn={turn}
                color={lamp === 'Green' ? '#16efae' : '#ffb703'}
            />
        )
    })
}
