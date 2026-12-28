import { useLayoutEffect, useMemo, useRef } from 'react'
import type { EntitySnapshot, Frame, NetworkView } from '@/generated'
import type { Route } from './driveGuide'

// Draw from the same lane edges as the scene, including one-way parking
// aisles. Cull by bounds before asking canvas to rasterize the paths.
function streets(view: NetworkView) {
    return view.road_surfaces
        .filter((s) => s.kind === 'driving')
        .map((s) => {
            const path = new Path2D()
            let west = Infinity,
                east = -Infinity,
                south = Infinity,
                north = -Infinity
            function point({ x, y }: { x: number; y: number }) {
                path.lineTo(x, y)
                west = Math.min(x, west)
                east = Math.max(x, east)
                south = Math.min(y, south)
                north = Math.max(y, north)
            }
            s.inner_boundary.forEach(point)
            for (let i = s.outer_boundary.length - 1; i >= 0; i--) point(s.outer_boundary[i])
            path.closePath()
            return { west, east, south, north, path }
        })
}

const width = 208,
    height = 114
export function GuideMap({
    view,
    frame,
    vehicle,
    route,
    progress,
    passenger,
}: {
    view: NetworkView
    frame: Frame
    vehicle: EntitySnapshot
    route: Route
    progress: number
    passenger?: EntitySnapshot
}) {
    const canvas = useRef<HTMLCanvasElement>(null)
    const roads = useMemo(() => streets(view), [view])
    const line = useMemo(() => {
        const path = new Path2D()
        for (const [x, y] of route.points) path.lineTo(x, y)
        return path
    }, [route])
    useLayoutEffect(() => {
        const c = canvas.current?.getContext('2d')
        if (!c) return
        c.setTransform(2, 0, 0, 2, 0, 0)
        c.fillStyle = '#182735'
        c.fillRect(0, 0, width, height)
        const {
            position: { x, y },
            yaw,
        } = vehicle.pose
        c.translate(width / 2, height * 0.73)
        c.save()
        const scale = passenger && Math.abs(vehicle.speed) < 5
            ? 2.75 - 0.345 * Math.abs(vehicle.speed)
            : 1.15 - Math.min(0.35, Math.abs(vehicle.speed) * 0.025)
        c.scale(scale, -scale)
        c.rotate(Math.PI / 2 - yaw)
        c.translate(-x, -y)
        c.fillStyle = c.strokeStyle = '#435668'
        c.lineWidth = 0.75
        for (const r of roads) {
            if (r.east < x - 158 || r.west > x + 158 || r.south > y + 158 || r.north < y - 158)
                continue
            c.fill(r.path)
            c.stroke(r.path)
        }
        c.lineJoin = c.lineCap = 'round'
        c.strokeStyle = '#0a172b'
        c.lineWidth = 7
        c.stroke(line)
        c.lineWidth = 4.2
        c.strokeStyle = '#77a7ba'
        c.stroke(line)
        c.strokeStyle = '#42e7c7'
        c.setLineDash([route.length - progress, route.length + 1])
        c.lineDashOffset = -progress
        c.stroke(line)
        for (const e of frame.snapshot.entities) {
            if (e.id === vehicle.id || !e.kind.endsWith('Vehicle')) continue
            const p = e.pose.position
            if (Math.abs(p.x - x) > 158 || Math.abs(p.y - y) > 158) continue
            c.fillStyle = e.brake_light ? '#ffaa85' : '#d2dce4'
            c.beginPath()
            c.arc(p.x, p.y, 1.4, 0, Math.PI * 2)
            c.fill()
        }
        c.setLineDash([])
        for (const cue of route.cues) {
            if (cue.at_m < progress - 5 || (cue.action !== 'stop' && cue.action !== 'finish'))
                continue
            const leg = route.legs.find((l) => l.start + l.size >= cue.at_m) ?? route.legs.at(-1)!
            const f = (cue.at_m - leg.start) / leg.size
            c.beginPath()
            c.arc(leg.ox + leg.dx * f, leg.oy + leg.dy * f, 4, 0, Math.PI * 2)
            c.lineWidth = 2
            c.strokeStyle = 'white'
            c.stroke()
            c.fillStyle = '#ef9335'
            c.fill()
        }
        if (passenger) {
            const p = passenger.pose.position
            c.beginPath()
            c.arc(p.x, p.y, 4.5 / scale, 0, Math.PI * 2)
            c.lineWidth = 1.6 / scale
            c.strokeStyle = '#182735'
            c.stroke()
            c.fillStyle = '#fff3ae'
            c.fill()
        }
        c.restore()
        c.beginPath()
        c.moveTo(0, -10)
        c.lineTo(-7, 7)
        c.lineTo(0, 4)
        c.lineTo(7, 7)
        c.closePath()
        c.lineWidth = 2
        c.strokeStyle = '#172d43'
        c.stroke()
        c.fillStyle = 'white'
        c.fill()
    }, [frame, vehicle, roads, route, line, progress, passenger])
    return (
        <canvas
            aria-hidden
            className="block w-full"
            ref={canvas}
            width={width * 2}
            height={height * 2}
        />
    )
}
