import { create } from 'zustand'

type Phase =
    'Loading scene tiles' | 'Loading satellite tiles' | 'Packaging project' | 'Downloading package'
type Task = { phase: Phase; loaded: number; total: number }
const tasks = new Map<symbol, Task>()
export const useBackground = create<{ current?: Task }>(() => ({}))

// No view-readiness flag depends on this queue. A user-requested export
// takes priority while the underlying streams continue independently.
function publish() {
    const all = [...tasks.values()]
    const current =
        all.find((t) => t.phase === 'Packaging project' || t.phase === 'Downloading package') ??
        all.at(-1)
    if (useBackground.getState().current !== current) useBackground.setState({ current })
}

export function backgroundTask() {
    const id = Symbol()
    return {
        report(phase: Phase, loaded: number, total: number) {
            const last = tasks.get(id)
            if (last?.phase === phase && last.loaded === loaded && last.total === total) return
            tasks.set(id, { phase, loaded, total })
            publish()
        },
        finish() {
            if (tasks.delete(id)) publish()
        },
    }
}

// Camera motion can cancel a request or change the visible tile set.
// Report what is ready in the current view and forget superseded work.
export function tileProgress(phase: 'Loading scene tiles' | 'Loading satellite tiles') {
    const task = backgroundTask()
    return (ready: number, total: number) => {
        if (ready >= total) task.finish()
        else task.report(phase, ready, total)
    }
}
