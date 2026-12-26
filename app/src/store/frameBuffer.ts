import type { Frame, ContactImpact, ActiveContact } from '@/generated'

import { recorder } from './recorder'
type Timed = { frame: Frame; received: number }
const stopped = (f: Frame) => f.paused || f.waiting_for_view || f.faulted
const interval = 125
const slots: (Timed | undefined)[] = Array(6)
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
    published = recorder.selected() ?? slots[head]?.frame
    listeners.forEach((fn) => fn())
}

export const frameBuffer = {
    push(frame: Frame, received = performance.now()) {
        recorder.capture(frame)
        const latest = slots[head]?.frame
        const changed = frame.run_id !== latest?.run_id || frame.session_id !== latest.session_id
        const interrupted = changed || stopped(frame) || stopped(latest)
        const measured = received - frame.sim_time * 1000
        if (interrupted || Math.abs(measured - origin) > 1000 * frame.dt * slots.length) {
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
        slots[head] = { frame, received }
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
        const selected = recorder.selected()
        if (selected) return { from: selected, to: selected, alpha: 1 }
        let right = slots[head]?.frame
        if (!right) return
        if (!stopped(right) && right.mode === 'realtime') {
            const at = (now - origin) / 1000 - right.dt * 2.2
            // After a stall, consume the backlog gradually rather than jumping on the next packet.
            const limit = presented + Math.max(0, now - sampledAt) * 0.00106
            presented = Math.min(
                right.sim_time,
                presented === -Infinity ? at : Math.max(presented, Math.min(at, limit)),
            )
            sampledAt = now
            for (let i = 1; i < slots.length; i++) {
                const left = slots[(head + slots.length - i) % slots.length]?.frame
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
    latest: () => recorder.selected() ?? slots[head]?.frame,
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
