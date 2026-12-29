import type { DriveGuide, Pose3 } from '@/generated'

export function prepareRoute(guide: DriveGuide) {
    const { points } = guide
    let length = 0
    const legs = points.slice(1).map(([x, y], i) => {
        const [ox, oy] = points[i]
        const dx = x - ox
        const dy = y - oy
        const size = Math.hypot(dx, dy)
        const start = length
        length += size
        return { ox, oy, dx, dy, size, start }
    })
    return { ...guide, legs, length }
}

export type Route = ReturnType<typeof prepareRoute>

export type GuidedRun = {
    runId: string
    vehicle: number
    name: string
    route: Route
}

// Prefer the current stretch of road at a crossing or the end of a loop.
// Far from the line, allow a driver who took a detour to rejoin downstream.
export function positionOnRoute(route: Route, pose: Pose3, last: number) {
    const { x, y } = pose.position
    const forwardX = Math.cos(pose.yaw),
        forwardY = Math.sin(pose.yaw)
    let best = Infinity,
        distance = Infinity,
        progress = last,
        bearing = 0
    for (const leg of route.legs) {
        const { ox, oy, dx, dy, size, start } = leg
        const t = Math.max(0, Math.min(1, ((x - ox) * dx + (y - oy) * dy) / (size * size)))
        const error = Math.hypot(ox + t * dx - x, oy + t * dy - y)
        const at = start + t * size
        const facing = (forwardX * dx + forwardY * dy) / size
        const cost = error + (1 - facing) * 3 + Math.min(12, 0.25 * Math.abs(at - last))
        if (cost < best) {
            best = cost
            distance = error
            progress = at
            bearing = facing
        }
    }
    const cue = route.cues.find((c) => c.at_m >= progress - (c.action === 'stop' ? 5 : 2))
    const off = distance > 11 || bearing < -0.4
    const done = !off && route.length - progress < 5
    return { progress, distance, off, done, cue }
}
