import { reduceMotion } from '@/lib/reveal'

type Tool =
    | 'road'
    | 'draw'
    | 'section'
    | 'traffic'
    | 'flow'
    | 'cycle'
    | 'run'
    | 'drive'
    | 'hood'
    | 'weather'
    | 'event'
    | 'study'

// A visual cue only. Never move keyboard focus, synthesize clicks or block input.
export async function spotlight(tool: Tool, signal: AbortSignal) {
    signal.throwIfAborted()
    if (reduceMotion.matches) return
    // Give lazily mounted panels a chance to commit. Hidden controls on narrow
    // layouts never hold up the tour.
    const deadline = performance.now() + 1200
    let target
    do {
        await new Promise(requestAnimationFrame)
        signal.throwIfAborted()
        target = document.querySelector<HTMLElement>(`[data-tour="${tool}"]`)
        if (target?.closest('[inert]')) return
        if (target && !document.documentElement.hasAttribute('data-reveal')) break
    } while (performance.now() < deadline)
    if (!target) return
    if (tool === 'section' || tool === 'event' || tool === 'study')
        target.scrollIntoView({ block: 'center', behavior: 'instant' })
    const rect = target.getBoundingClientRect()
    const hit = document.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2)
    if (!target.contains(hit)) return

    const ring = document.createElement('div')
    ring.className = 'demo-spotlight'
    ring.ariaHidden = 'true'
    // The drive bar moves when the inspector retracts. Follow its real position
    // in the layout engine, with a measured position for older browsers.
    target.classList.add('demo-anchor')
    ring.style.setProperty('--top', rect.top + 'px')
    ring.style.setProperty('--right', innerWidth - rect.right + 'px')
    ring.style.setProperty('--bottom', innerHeight - rect.bottom + 'px')
    ring.style.setProperty('--left', rect.left + 'px')
    const label = target.getAttribute('aria-label')
    if (label && !target.textContent) ring.dataset.label = label
    document.body.append(ring)
    const animation = ring.animate(
        [
            { opacity: 0 },
            { opacity: 1, offset: 0.18 },
            { opacity: 1, offset: 0.72 },
            { opacity: 0 },
        ],
        { duration: 900, easing: 'ease-in-out' },
    )
    const cancel = () => animation.cancel()
    signal.addEventListener('abort', cancel)
    window.addEventListener('resize', cancel)
    try {
        await animation.finished.catch(() => {})
    } finally {
        ring.remove()
        target.classList.remove('demo-anchor')
        signal.removeEventListener('abort', cancel)
        window.removeEventListener('resize', cancel)
    }
    signal.throwIfAborted()
}
