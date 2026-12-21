import { create } from 'zustand'

type Phase = 'Initializing renderer' | 'Loading street scene' | 'Loading 3D assets'
type Progress = { phase: Phase; loaded: number; total: number; owner?: symbol }
export const useLoading = create<Progress>(() => ({
    phase: 'Initializing renderer',
    loaded: 0,
    total: 0,
}))

// Stale asynchronous completions must not dismiss a newer project or renderer.
export function startLoading(phase: Phase, total = 1) {
    const owner = Symbol()
    useLoading.setState({ owner, phase, total, loaded: 0 })
    function update(change: (p: Progress) => Partial<Progress>) {
        useLoading.setState((p) => (p.owner === owner ? change(p) : p))
    }
    return {
        add(count: number) {
            update((p) => ({ total: p.total + count }))
        },
        advance() {
            update((p) => ({ loaded: p.loaded + 1 }))
        },
        finish() {
            update((p) => ({ owner: undefined, loaded: p.total }))
        },
    }
}
