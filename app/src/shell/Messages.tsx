import { useEffect } from 'react'
import { Check, CircleAlert, Info, Logs, TriangleAlert, Trash2 } from 'lucide-react'
import { useTranslation } from 'react-i18next'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { Button } from '@/components/ui/button'
import { useNotices } from '@/store/notices'
import './messages.css'

const icons = { success: Check, warning: TriangleAlert, error: CircleAlert, info: Info }

function useCurrent(channel: 'local' | 'status') {
    const message = useNotices((s) => s[channel])
    useEffect(() => {
        if (!message) return
        const delay =
            message.level === 'success' ? 2600 : Math.min(10000, 4600 + message.text.length * 28)
        const timer = window.setTimeout(() => {
            if (useNotices.getState()[channel] === message)
                useNotices.setState({ [channel]: undefined })
        }, delay)
        return () => clearTimeout(timer)
    }, [message, channel])
    return message
}

export function EditorFeedback() {
    const current = useCurrent('local')
    return (
        <div role="alert" className="edit-feedback">
            {current && (
                <div key={current.id}>
                    {current.level === 'info' ? <Info size={14} /> : <TriangleAlert size={14} />}
                    <span>{current.text}</span>
                </div>
            )}
        </div>
    )
}

export function StatusMessages({ hint }: { hint?: string }) {
    const { t, i18n } = useTranslation()
    const current = useCurrent('status')
    const history = useNotices((s) => s.history)
    const Icon = current && icons[current.level]
    const label = t('Message history')
    return (
        <Popover>
            <PopoverTrigger asChild>
                <button type="button" className="message-line" title={label} aria-label={label}>
                    <span role="status" data-level={current?.level}>
                        {Icon && <Icon size={13} />}
                        <span>{current?.text ?? hint}</span>
                    </span>
                    <Logs size={13} />
                    <small>{history.length}</small>
                </button>
            </PopoverTrigger>
            <PopoverContent align="end" side="top" className="message-log" aria-label={label}>
                <div className="flex items-center justify-between">
                    <strong>{label}</strong>
                    <Button
                        size="icon-xs"
                        variant="ghost"
                        disabled={!history.length}
                        title={t('Clear messages')}
                        aria-label={t('Clear messages')}
                        onClick={() =>
                            useNotices.setState({
                                history: [],
                                local: undefined,
                                status: undefined,
                            })
                        }
                    >
                        <Trash2 />
                    </Button>
                </div>
                {!history.length && <p>{t('No messages')}</p>}
                <ol>
                    {history.map((m) => {
                        const Mark = icons[m.level]
                        return (
                            <li key={m.id} data-level={m.level}>
                                <time>
                                    {m.time.toLocaleTimeString(i18n.language, { hour12: false })}
                                </time>
                                <Mark size={13} />
                                <div>
                                    {m.editor && <b>{t(m.editor)} · </b>}
                                    {m.text}
                                    {m.count > 1 && <small> ×{m.count}</small>}
                                    {m.detail && <p>{m.detail}</p>}
                                </div>
                            </li>
                        )
                    })}
                </ol>
            </PopoverContent>
        </Popover>
    )
}
