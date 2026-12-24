import { useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Input } from './input'

type Props = {
    label: string
    value: number
    min?: number
    max?: number
    step?: number
    set: (n: number) => void
    disabled?: boolean
}

export function NumberInput({
    label,
    value,
    min = 0,
    max = Number.MAX_SAFE_INTEGER,
    step = 1,
    set,
    disabled,
}: Props) {
    const { t } = useTranslation()
    const [draft, show] = useState<string>()
    const drag = useRef<{
        id: number
        x: number
        start: number
        moved: boolean
        next: number
    } | null>(null)
    const snap = (v: number) =>
        Math.min(max, Math.max(min, Number((Math.round(v / step) * step).toFixed(6))))
    function finish(n?: number) {
        drag.current = null
        show(undefined)
        if (n !== undefined && Number.isFinite(n) && snap(n) !== value) set(snap(n))
    }
    return (
        <Input
            className="font-mono tabular-nums cursor-ew-resize focus:cursor-text touch-pan-y"
            aria-label={label}
            role="spinbutton"
            aria-valuemin={min}
            aria-valuemax={max}
            aria-valuenow={value}
            title={t('Drag to adjust')}
            disabled={disabled}
            inputMode="decimal"
            value={
                draft ?? Number(value.toFixed(Math.max(3, String(step).split('.')[1]?.length ?? 0)))
            }
            onChange={(ev) => show(ev.target.value)}
            onPointerDown={(ev) => {
                if (ev.button !== 0 || !ev.isPrimary || document.activeElement === ev.currentTarget)
                    return
                ev.preventDefault()
                if (document.activeElement instanceof HTMLInputElement)
                    document.activeElement.blur()
                ev.currentTarget.setPointerCapture(ev.pointerId)
                drag.current = {
                    id: ev.pointerId,
                    x: ev.clientX,
                    start: value,
                    moved: false,
                    next: value,
                }
            }}
            onPointerMove={(ev) => {
                const d = drag.current
                if (!d || d.id !== ev.pointerId) return
                const dx = ev.clientX - d.x
                if (!d.moved && Math.abs(dx) < 4) return
                d.moved = true
                d.next = snap(
                    d.start +
                        dx * step * (ev.shiftKey ? 0.05 : ev.ctrlKey || ev.metaKey ? 2 : 0.25),
                )
                show(String(d.next))
            }}
            onPointerUp={(ev) => {
                const d = drag.current
                if (!d || d.id !== ev.pointerId) return
                finish(d.moved ? d.next : undefined)
                ev.currentTarget.releasePointerCapture(ev.pointerId)
                if (!d.moved) {
                    ev.currentTarget.focus()
                    ev.currentTarget.select()
                }
            }}
            onLostPointerCapture={() => {
                if (drag.current) finish()
            }}
            onKeyDown={(ev) => {
                if (ev.key === 'Escape') {
                    ev.stopPropagation()
                    finish()
                }
                if (ev.key === 'Enter') ev.currentTarget.blur()
                if (ev.key === 'ArrowUp' || ev.key === 'ArrowDown') {
                    ev.preventDefault()
                    const n = Number(draft ?? value)
                    show(
                        String(
                            snap(
                                (Number.isFinite(n) ? n : value) +
                                    (ev.key === 'ArrowUp' ? step : -step),
                            ),
                        ),
                    )
                }
            }}
            onBlur={() => finish(draft?.trim() ? Number(draft) : undefined)}
        />
    )
}
