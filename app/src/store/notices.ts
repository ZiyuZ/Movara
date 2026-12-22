import { create } from 'zustand'
import { InvalidRequest, VersionConflict } from '@/api/http'
import { diagnostic } from '@/i18n'
import { useUI } from './uiStore'

type Level = 'error' | 'warning' | 'info' | 'success'
type Editor = 'road' | 'traffic'
type Message = {
    id: number
    time: Date
    level: Level
    text: string
    detail?: string
    editor?: Editor
    count: number
}
type Messages = {
    local?: Message
    status?: Message
    history: Message[]
}

export const useNotices = create<Messages>(() => ({ history: [] }))
let serial = 0
function publish(level: Level, text: string, detail?: string, editor?: Editor) {
    const { history } = useNotices.getState()
    const last = history[0]
    const same =
        last &&
        last.text === text &&
        last.detail === detail &&
        last.level === level &&
        last.editor === editor
    const message = {
        id: ++serial,
        time: new Date(),
        text,
        detail,
        level,
        editor,
        count: same ? last.count + 1 : 1,
    }
    useNotices.setState({
        history: [message, ...history.slice(same ? 1 : 0, same ? 50 : 49)],
        ...(editor ? { local: message } : { status: message }),
    })
}

export function notify(level: Level, text: string, detail?: string) {
    publish(level, text, detail)
}

export function editHint(text: string) {
    publish('info', text, undefined, 'road')
}

export function report(reason: unknown) {
    notify('error', diagnostic(reason))
}

export function editFeedback(editor: Editor, projectId: string | undefined, error?: unknown) {
    const ui = useUI.getState()
    const active = ui.mode === editor && ui.projectId === projectId
    if (error === undefined) {
        if (active) useNotices.setState({ local: undefined })
        return
    }
    if (!(error instanceof InvalidRequest || error instanceof VersionConflict)) {
        report(error)
        return
    }
    if (!active) return
    publish('error', diagnostic(error), undefined, editor)
}

const unsubscribe = useUI.subscribe((ui, previous) => {
    if (ui.mode !== previous.mode || ui.projectId !== previous.projectId)
        useNotices.setState({ local: undefined })
})
if (import.meta.hot) import.meta.hot.dispose(unsubscribe)
