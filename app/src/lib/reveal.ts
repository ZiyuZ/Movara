import type { LayoutEdit } from '@/generated'

export const reduceMotion = matchMedia('(prefers-reduced-motion: reduce)')

export function skipReveal() {
    if (!current) return
    const transition = current
    current = undefined
    delete document.documentElement.dataset.reveal
    try {
        transition.skipTransition()
    } catch {
        // Already finished or skipped.
    }
}

// Snapshot the workspace once, leaving camera motion and simulation frames live.
// The old layer falls away in drawing order. No readback from the 3D canvas.
export async function reveal(update: () => void, edits?: LayoutEdit[]) {
    if (
        !document.startViewTransition ||
        document.hidden ||
        reduceMotion.matches
    ) {
        update()
        return
    }
    const root = document.documentElement
    const road = edits?.length === 1 ? edits[0] : undefined
    let direction = 'fade'
    if (road?.kind === 'draw_road') {
        const dx = road.end[0] - road.start[0]
        const dy = road.end[1] - road.start[1]
        direction =
            Math.abs(dx) > Math.abs(dy) ? (dx > 0 ? 'east' : 'west') : dy > 0 ? 'north' : 'south'
    }
    root.dataset.reveal = direction
    const transition = document.startViewTransition(update)
    // Rapid edits may supersede a transition before it starts animating.
    // Only the visual snapshot is optional. Propagate any update failure below.
    void transition.ready.catch(() => {})
    current = transition
    const clear = () => {
        if (current === transition) {
            delete root.dataset.reveal
            current = undefined
        }
    }
    void transition.finished.then(clear, clear)
    await transition.updateCallbackDone
}
let current: ViewTransition | undefined

if (typeof window !== 'undefined') {
    window.addEventListener('pointerdown', () => {
        if (current && document.documentElement.dataset.reveal === 'fade') skipReveal()
    }, { capture: true, passive: true })
}
