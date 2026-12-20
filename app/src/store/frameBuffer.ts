import type { Frame, ContactImpact, ActiveContact } from '@/generated'

type Timed = { frame: Frame; received: number }
const interval = 125
const slots: (Timed | undefined)[] = Array(3)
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
    published = slots[head]?.frame
    listeners.forEach((fn) => fn())
}

export const frameBuffer = {
    push(frame: Frame, received = performance.now()) {
        const latest = slots[head]?.frame
        const changed = frame.run_id !== latest?.run_id || frame.session_id !== latest.session_id
        if (changed) {
            slots.fill(undefined)
            impact = undefined
        }
        const contacts = frame.snapshot.active_contacts
        if (!contacts.length) impact = undefined
        else
            impact =
                frame.snapshot.impacts.findLast((i) => contacts.some((c) => c.id === i.id)) ??
                impact
        if (changed || frame.tick !== latest.tick) head = (head + 1) % 3
        slots[head] = { frame, received }
        const remaining = interval - (performance.now() - lastPublished)
        if (
            changed ||
            remaining <= 0 ||
            contacts.length !== latest.snapshot.active_contacts.length ||
            frame.faulted !== latest.faulted ||
            frame.paused !== latest.paused
        )
            publish()
        else timer ??= window.setTimeout(publish, remaining)
    },
    impact: () => impact,
    clear() {
        impact = undefined
        slots.fill(undefined)
        head = -1
        publish()
    },
    // Render one step behind the host. Never extrapolate through a pause or reset.
    sample(now = performance.now(), delay?: number) {
        let right = slots[head]
        if (!right) return
        const at = now - (delay ?? right.frame.dt * 1000)
        if (!right.frame.paused && !right.frame.faulted) {
            for (let i = 1; i < 3; i++) {
                const left = slots[(head + 3 - i) % 3]
                if (!left) break
                if (at >= left.received) {
                    const duration = right.received - left.received
                    const alpha = duration > 0 ? Math.min(1, (at - left.received) / duration) : 1
                    return { from: left.frame, to: right.frame, alpha }
                }
                right = left
            }
        }
        return { from: right.frame, to: right.frame, alpha: 1 }
    },
    latest: () => slots[head]?.frame,
    read: () => published,
    subscribe(fn: () => void) {
        listeners.add(fn)
        return () => {
            listeners.delete(fn)
        }
    },
}

export function hasContact(contacts: ActiveContact[], id: number) {
    for (const contact of contacts) if (contact.first === id || contact.second === id) return true
    return false
}
