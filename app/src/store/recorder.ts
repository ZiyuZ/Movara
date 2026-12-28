import type { Frame, DomainEvent, ContactImpact } from '@/generated'
import { useUI } from './uiStore'

// All consumers use the same presentation time, including the exact endpoints
// at which a contact sound, a light change and the stopped poses coincide.
export function sampleAt(from: Frame, to: Frame, clock: number) {
    const span = to.sim_time - from.sim_time
    const time = Math.min(to.sim_time, Math.max(from.sim_time, clock))
    return { from, to, time, alpha: span > 0 ? (time - from.sim_time) / span : 1 }
}

export type LogEntry = { index: number; tick: number; sim_time: number } & (
    { event: DomainEvent } | { impact: ContactImpact }
)

// Absolute indices stay stable as the live window advances. Missing ticks are never fabricated.
const frames = new Map<number, Frame>()
const entries = new Map<number, LogEntry[]>()
const limit = 3000
let first = 0,
    last = -1,
    participants = 0
let cursor: number | undefined
let replayEnd: number | undefined
let speed = 1,
    raf = 0,
    wall = 0,
    playTime = 0
let revision = 0
const listeners = new Set<() => void>()
function notify() {
    revision++
    listeners.forEach((fn) => fn())
}
function stop() {
    replayEnd = undefined
    cancelAnimationFrame(raf)
    raf = 0
}
function advance(now: number) {
    if (cursor === undefined) return
    playTime += (Math.max(0, now - wall) * (replayEnd === undefined ? speed : 0.5)) / 1000
    wall = now
    const prev = cursor
    while (cursor < last && frames.get(cursor + 1)!.sim_time <= playTime) cursor++
    if (replayEnd !== undefined && cursor >= replayEnd) return live()
    raf = cursor === last ? 0 : requestAnimationFrame(advance)
    if (prev !== cursor || !raf) notify()
}
function play() {
    playTime = frames.get(cursor ?? first)!.sim_time
    wall = performance.now()
    raf = requestAnimationFrame(advance)
    notify()
}
function seek(index: number) {
    stop()
    if (last < 0) return
    cursor = Math.max(first, Math.min(last, index))
    useUI.setState({ reviewing: true })
    notify()
}
function live() {
    stop()
    cursor = undefined
    if (useUI.getState().reviewing) useUI.setState({ reviewing: false })
    notify()
}
function clear() {
    frames.clear()
    entries.clear()
    participants = first = 0
    last = -1
    live()
}

// Phases belong to the received trajectory, so seeks don't integrate distance from an unrelated pose.
const phases = new WeakMap<Frame, Float64Array>()
const curbFractions = new WeakMap<Frame, Float32Array>()
function motionPhases(frame: Frame, prev?: Frame) {
    const before = prev?.snapshot.entities
    const old = prev && phases.get(prev)
    const values = new Float64Array(frame.snapshot.entities.length)
    const lift = new Float32Array(values.length)
    const priorLift = prev && curbFractions.get(prev)
    let j = 0
    frame.snapshot.entities.forEach((e, i) => {
        while (before && j < before.length && before[j].id < e.id) j++
        const a = before?.[j]
        const behavior = e.pedestrian_behavior
        const onCurb =
            behavior &&
            ('SidewalkWalk' in behavior ||
                'SidewalkRide' in behavior ||
                'WaitingAtCrosswalk' in behavior)
        lift[i] = onCurb ? 1 : 0
        let phase = 0
        if (old && a?.id === e.id) {
            const p = e.pose.position,
                q = a.pose.position
            const d = Math.hypot(p.x - q.x, p.y - q.y, p.z - q.z)
            // Roll off the curb over a short distance, independent of rendering fps.
            if (priorLift && e.control_mode === 'ExternalControl' && !e.kind.endsWith('Vehicle')) {
                const rise = d / 0.45
                lift[i] = onCurb ? Math.min(1, priorLift[j] + rise) : Math.max(0, priorLift[j] - rise)
            } else if (priorLift && behavior && !onCurb) {
                lift[i] = Math.max(0, priorLift[j] - d / 0.45)
                if ('Crossing' in behavior) {
                    const end = behavior.Crossing.target
                    const remaining = Math.hypot(end.x - p.x, end.y - p.y)
                    lift[i] = Math.max(lift[i], 1 - remaining / 0.45)
                }
            }
            const forward = (p.x - q.x) * Math.cos(e.pose.yaw) + (p.y - q.y) * Math.sin(e.pose.yaw)
            // The renderer knows the loaded skeleton's stride. Store metres only.
            const backwards = e.kind === 'Pedestrian' ? e.speed < 0 : forward < 0
            phase = old[j] + (backwards ? -d : d)
        }
        // A passenger can be between the open door and the sidewalk
        // while still following a walking route.
        if (e.curb_fraction != null) lift[i] = e.curb_fraction
        values[i] = phase
    })
    curbFractions.set(frame, lift)
    phases.set(frame, values)
}
function capture(frame: Frame) {
    let prev = frames.get(last)
    if (prev && (frame.run_id !== prev.run_id || frame.session_id !== prev.session_id)) {
        clear()
        prev = undefined
    }
    if (prev && frame.tick < prev.tick) return
    motionPhases(frame, prev)
    if (frame.tick === prev?.tick) participants -= prev.snapshot.entities.length
    else last++
    frames.set(last, frame)
    participants += frame.snapshot.entities.length
    const { tick, sim_time, snapshot } = frame
    if (snapshot.events?.length || snapshot.impacts.length) {
        const at = { index: last, tick, sim_time }
        const logs = entries.get(last) ?? []
        for (const event of snapshot.events ?? []) {
            if (
                !logs.some((e) => 'event' in e && JSON.stringify(e.event) === JSON.stringify(event))
            )
                logs.push({ ...at, event })
        }
        for (const impact of snapshot.impacts) {
            if (!logs.some((e) => 'impact' in e && e.impact.id === impact.id))
                logs.push({ ...at, impact })
        }
        entries.set(last, logs)
    }
    while (first < last && (frames.size > limit || participants > 240000)) {
        participants -= frames.get(first)!.snapshot.entities.length
        frames.delete(first)
        entries.delete(first++)
    }
    if (cursor !== undefined && cursor < first) seek(first)
}
function download() {
    const latest = frames.get(last)
    if (!latest) return
    const { project_id, session_id, run_id, dt, mode } = latest
    const parts: BlobPart[] = [
        JSON.stringify({ project_id, session_id, run_id, dt, mode, first_index: first }).slice(
            0,
            -1,
        ),
        ',"frames":[',
    ]
    // Encode in chunks to avoid a second monolithic copy of the run.
    let chunk = ''
    for (const [key, f] of frames) {
        const { tick, sim_time, paused, waiting_for_view, faulted, ego_entity_id, snapshot } = f
        chunk +=
            (key === first ? '' : ',') +
            JSON.stringify({
                tick,
                sim_time,
                paused,
                waiting_for_view,
                faulted,
                ego_entity_id,
                snapshot,
            })
        if (chunk.length > 1048576) {
            parts.push(new Blob([chunk]))
            chunk = ''
        }
    }
    parts.push(chunk, '],"events":', JSON.stringify(Array.from(entries.values()).flat()), '}')
    const a = document.createElement('a')
    a.href = URL.createObjectURL(new Blob(parts, { type: 'application/json' }))
    a.download = 'movara-' + run_id + '.json'
    a.click()
    window.setTimeout(() => URL.revokeObjectURL(a.href), 30000)
}
export const recorder = {
    capture,
    clear,
    live,
    seek,
    download,
    curbFraction: (frame: Frame, i: number) => curbFractions.get(frame)?.[i] ?? 0,
    phase: (frame: Frame, i: number) => phases.get(frame)?.[i],
    // The timeline and inspector select exact ticks. Render in between while playing.
    sample() {
        if (cursor === undefined) return
        const from = frames.get(cursor)
        if (!from) return
        const to = (raf ? frames.get(cursor + 1) : undefined) ?? from
        return sampleAt(from, to, playTime)
    },
    inClip: () => replayEnd !== undefined,
    replayWindow(start: number, end: number) {
        if (last <= first) return
        let finish = last
        while (finish > first && frames.get(finish)!.sim_time > end) finish--
        let index = finish
        while (index > first && frames.get(index)!.sim_time > start) index--
        stop()
        cursor = index
        replayEnd = finish
        useUI.setState({ reviewing: true })
        play()
    },
    selected: () => (cursor === undefined ? undefined : frames.get(cursor)),
    at: (index: number) => frames.get(index),
    // Sound updates at a lower rate than simulation. Read every onset that
    // crossed the display clock, even if its one-tick snapshot was skipped.
    impactsBetween(start: number, end: number, visit: (hit: ContactImpact, frame: Frame) => void) {
        if (!entries.size || end <= start) return
        for (let i = cursor ?? last; i >= first; i--) {
            const frame = frames.get(i)!
            if (frame.sim_time <= start) break
            const events = entries.get(i)
            if (!events || frame.sim_time > end) continue
            for (const log of events) if ('impact' in log) visit(log.impact, frame)
        }
    },
    logs: () => Array.from(entries.values()).flat(),
    state: () => ({ first, last, index: cursor ?? last, playing: !!raf, speed }),
    read: () => revision,
    subscribe(fn: () => void) {
        listeners.add(fn)
        return () => {
            listeners.delete(fn)
        }
    },
    rate(value: number) {
        speed = value
        notify()
    },
    toggle() {
        if (raf) {
            stop()
            notify()
            return
        }
        if (last <= first) return
        if (cursor === undefined || cursor === last) seek(first)
        play()
    },
}
const detach = useUI.subscribe((s) => {
    if (s.reviewing && s.mode !== 'drive' && (s.mode !== 'simulate' || replayEnd !== undefined))
        live()
})
if (import.meta.hot)
    import.meta.hot.dispose(() => {
        stop()
        detach()
    })
