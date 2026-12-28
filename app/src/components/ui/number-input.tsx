import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { notify } from '@/store/notices'
import { Input } from './input'
import { Tooltip, TooltipContent, TooltipTrigger } from './tooltip'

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
    const [checked, check] = useState(false)
    const [blurNotice, setBlurNotice] = useState(false)
    const [scrubbing, setScrubbing] = useState(false)
    const noticeTimer = useRef<number | undefined>(undefined)
    const editing = useRef<AbortController | null>(null)
    const drag = useRef<{
        id: number
        x: number
        start: number
        moved: boolean
        next: number
    } | null>(null)
    const snap = (v: number) =>
        Math.min(max, Math.max(min, Number((Math.round(v / step) * step).toFixed(6))))
    const n = draft === undefined ? value : draft.trim() ? Number(draft) : NaN
    const valid = Number.isFinite(n) && n >= min && n <= max
    const invalid = (checked && !valid) || blurNotice
    const guidance = () =>
        max === Number.MAX_SAFE_INTEGER
            ? t('Number minimum', { min })
            : t('Number range', { min: +min.toFixed(6), max: +max.toFixed(6) })

    useEffect(
        () => () => {
            editing.current?.abort()
            clearTimeout(noticeTimer.current)
        },
        [],
    )
    function finish(next?: number) {
        editing.current?.abort()
        editing.current = null
        drag.current = null
        setScrubbing(false)
        show(undefined)
        check(false)
        if (next !== undefined && snap(next) !== value) set(snap(next))
    }
    function begin(input: HTMLInputElement) {
        if (editing.current) return
        // Dragging doesn't focus the input. Handle Esc before any enclosing dialog
        // or canvas receives it, and disarm blur before discarding the draft.
        const session = new AbortController()
        editing.current = session
        window.addEventListener(
            'keydown',
            (ev) => {
                if (ev.key !== 'Escape' || ev.isComposing) return
                ev.stopPropagation()
                ev.preventDefault()
                if (drag.current) input.releasePointerCapture(drag.current.id)
                finish()
                input.blur()
            },
            { capture: true, signal: session.signal },
        )
    }
    const input = (
        <Input
            className="font-mono tabular-nums cursor-ew-resize focus:cursor-text touch-pan-y"
            aria-label={label}
            role="spinbutton"
            aria-valuemin={min}
            aria-valuemax={max}
            aria-valuenow={valid ? n : value}
            aria-invalid={invalid || undefined}
            data-scrubbing={scrubbing || undefined}
            title={invalid ? undefined : t('Drag to adjust')}
            disabled={disabled}
            inputMode="decimal"
            value={
                draft ?? Number(value.toFixed(Math.max(3, String(step).split('.')[1]?.length ?? 0)))
            }
            onFocus={(ev) => {
                clearTimeout(noticeTimer.current)
                setBlurNotice(false)
                begin(ev.currentTarget)
            }}
            onChange={(ev) => {
                show(ev.target.value)
                check(false)
                setBlurNotice(false)
            }}
            onPointerDown={(ev) => {
                if (ev.button !== 0 || !ev.isPrimary || document.activeElement === ev.currentTarget)
                    return
                ev.preventDefault()
                if (document.activeElement instanceof HTMLInputElement)
                    document.activeElement.blur()
                ev.currentTarget.setPointerCapture(ev.pointerId)
                begin(ev.currentTarget)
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
                if (!d.moved) setScrubbing(true)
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
                if (ev.nativeEvent.isComposing) return
                if (ev.key === 'Enter') {
                    ev.preventDefault()
                    if (valid) ev.currentTarget.blur()
                    else {
                        check(true)
                        ev.currentTarget.select()
                    }
                }
                if (ev.key === 'ArrowUp' || ev.key === 'ArrowDown') {
                    ev.preventDefault()
                    show(String(snap((valid ? n : value) + (ev.key === 'ArrowUp' ? step : -step))))
                }
            }}
            onBlur={() => {
                if (!editing.current) return
                if (!valid && draft !== undefined) {
                    notify('warning', t('Number unchanged', { label }) + ' ' + guidance())
                    setBlurNotice(true)
                    clearTimeout(noticeTimer.current)
                    noticeTimer.current = window.setTimeout(() => setBlurNotice(false), 2600)
                }
                finish(valid && draft !== undefined ? n : undefined)
            }}
        />
    )
    return (
        <Tooltip open={invalid} disableHoverableContent>
            <TooltipTrigger asChild>{input}</TooltipTrigger>
            {invalid && (
                <TooltipContent
                    role="alert"
                    sideOffset={5}
                    collisionPadding={6}
                    className="pointer-events-none max-w-64"
                >
                    {guidance()}
                </TooltipContent>
            )}
        </Tooltip>
    )
}
