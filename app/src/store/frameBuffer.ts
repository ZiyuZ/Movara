import type { Frame, ContactImpact, ActiveContact } from '@/generated'

import { recorder } from './recorder'
const stopped = (f: Frame) => f.paused || f.waiting_for_view || f.faulted
const interval = 125
// References only (the recorder owns the snapshots). Keep enough history to
// span a slow asset upload even at 50 Hz without discarding the interpolation pair.
const slots: (Frame | undefined)[] = Array(64)
let origin = 0
let presented = -Infinity
let sampledAt = 0
let head = -1
let impact: ContactImpact | undefined
let published: Frame | undefined
let lastPublished = -Infinity
let timer: number | undefined
const listeners = new Set<() => void>()

function publish() {
    window.clearTimeout(timer)
    timer = undefined
    lastPublished = performance.now()
    published = recorder.selected() ?? slots[head]
    listeners.forEach((fn) => fn())
}

export const frameBuffer = {
    push(frame: Frame, received = performance.now()) {
        recorder.capture(frame)
        const latest = slots[head]
        const changed = frame.run_id !== latest?.run_id || frame.session_id !== latest.session_id
        const interrupted = changed || stopped(frame) || stopped(latest)
        const measured = received - frame.sim_time * 1000
        if (interrupted || frame.tick < latest.tick) {
            slots.fill(undefined)
            head = -1
            origin = measured
            presented = -Infinity
        } else if (frame.tick !== latest.tick) {
            // Track clock drift slowly. A delayed packet must not stretch a single simulation step.
            const correction = (measured - origin) * 0.055
            origin += Math.max(-1, Math.min(1, correction))
        }
        if (changed) impact = undefined
        const contacts = frame.snapshot.active_contacts
        if (!contacts.length) impact = undefined
        else
            impact =
                frame.snapshot.impacts.findLast((i) => contacts.some((c) => c.id === i.id)) ??
                impact
        if (head < 0 || changed || frame.tick !== latest.tick) head = (head + 1) % slots.length
        slots[head] = frame
        const remaining = interval - (performance.now() - lastPublished)
        if (
            changed ||
            remaining <= 0 ||
            contacts.length !== latest.snapshot.active_contacts.length ||
            frame.faulted !== latest.faulted ||
            frame.waiting_for_view !== latest.waiting_for_view ||
            frame.paused !== latest.paused
        )
            publish()
        else timer ??= window.setTimeout(publish, remaining)
    },
    impact: () => {
        const frame = recorder.selected()
        if (!frame) return impact
        const contacts = frame.snapshot.active_contacts
        const found = recorder
            .logs()
            .findLast(
                (e) =>
                    'impact' in e &&
                    e.tick <= frame.tick &&
                    contacts.some((c) => c.id === e.impact.id),
            )
        return found && 'impact' in found ? found.impact : undefined
    },
    clear() {
        impact = undefined
        slots.fill(undefined)
        head = -1
        recorder.clear()
    },
    // Reconstruct the realtime clock in simulation seconds. Commands at the same tick
    // replace data without retiming motion. Manual steps and paused frames are authoritative.
    sample(now = performance.now()) {
        const replay = recorder.sample()
        if (replay) return replay
        let right = slots[head]
        if (!right) return
        if (!stopped(right) && right.mode === 'realtime') {
            // A delayed batch of messages must not reset the presentation clock.
            // Steer its rate towards the buffered time, never step its phase per packet.
            const at = (now - origin) / 1000 - right.dt * 2.2
            const elapsed = Math.max(0, now - sampledAt)
            if (presented === -Infinity || elapsed > 1000) {
                presented = at
            } else if (elapsed > 0) {
                const step = elapsed / 1000
                const drift = at - (presented + step)
                presented += step * (1 + Math.max(-0.08, Math.min(0.08, drift * 2)))
            }
            presented = Math.min(right.sim_time, presented)
            sampledAt = now
            for (let i = 1; i < slots.length; i++) {
                const left = slots[(head + slots.length - i) % slots.length]
                if (!left) break
                if (presented >= left.sim_time) {
                    const alpha = (presented - left.sim_time) / (right.sim_time - left.sim_time)
                    return { from: left, to: right, alpha }
                }
                right = left
            }
        }
        return { from: right, to: right, alpha: 1 }
    },
    latest: () => recorder.selected() ?? slots[head],
    read: () => published,
    subscribe(fn: () => void) {
        listeners.add(fn)
        return () => {
            listeners.delete(fn)
        }
    },
}

const unsubscribe = recorder.subscribe(() => {
    presented = -Infinity
    publish()
})

if (import.meta.hot) import.meta.hot.dispose(unsubscribe)
export function hasContact(contacts: ActiveContact[], id: number) {
    for (const contact of contacts) if (contact.first === id || contact.second === id) return true
    return false
}
