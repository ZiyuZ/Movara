import { create } from 'zustand'

// Only edits made through this window's editors need a reminder. The scripted
// tour also writes revisions, but never goes through these mutation handlers.
type Changes = Record<string, number>
export const useUnexported = create<Changes>(() => ({}))
let serial = 0

export function markEdited(id: string) {
    useUnexported.setState({ [id]: ++serial })
}

export function markExported(id: string, version: number | undefined) {
    const edits = useUnexported.getState()
    if (!version || edits[id] !== version) return
    const remaining = { ...edits }
    delete remaining[id]
    useUnexported.setState(remaining, true)
}
