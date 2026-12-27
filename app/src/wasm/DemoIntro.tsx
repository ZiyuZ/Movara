import { createPortal } from 'react-dom'
import { reduceMotion } from '@/lib/reveal'
import { useEffect, useEffectEvent, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import {
    CarFront,
    Route,
    RotateCcw,
    Waypoints,
    FastForward,
    Play,
    X,
    CircleCheck,
    ArrowUp,
} from 'lucide-react'
import { Button } from '@/components/ui/button'
import { useCamera } from '@/store/camera'
import { downloadSize } from '@/lib/bytes'
import { useDownloads } from '@/store/downloads'
import { useQueryClient } from '@tanstack/react-query'
import { preparingView, usePreparation } from '@/store/loading'
import { recorder } from '@/store/recorder'
import { useUI } from '@/store/uiStore'
import { settled } from '@/store/viewport'
import { chapters, playTour, type Shot } from './tour'
import { report } from '@/store/notices'
import { useFrameInfo, type WorkspaceData } from '@/shell/useWorkspace'
import { drivingBasics } from '@/shell/DrivingKeys'
import { observedActor } from '@/viewport/pose'

const introMs = 4500

function Welcome({ start, stop }: { start: () => void; stop: () => void }) {
    const { t } = useTranslation()
    return (
        <div className="demo-intro demo-welcome">
            <section className="demo-card" aria-live="polite">
                <div className="flex items-center gap-2 text-xs font-medium text-primary">
                    <Route className="size-4" />
                    Movara · {t('Online demo')}
                </div>
                <h2 className="mt-3 font-semibold">{t('Tour starting soon')}</h2>
                <p className="mt-1.5 text-sm leading-relaxed text-muted-foreground">
                    {t('Tour overview')}
                </p>
                <div className="mt-4 flex justify-end gap-2">
                    <Button size="sm" variant="ghost" onClick={stop}>
                        {t('Skip tour')}
                    </Button>
                    <Button size="sm" onClick={start}>
                        <Play />
                        {t('Start now')}
                    </Button>
                </div>
                <div className="demo-countdown" style={{ animationDuration: introMs + 'ms' }} />
            </section>
        </div>
    )
}

export function DemoHandoff({ run, dismiss }: { run: string; dismiss: () => void }) {
    const { t } = useTranslation()
    const frame = useFrameInfo()
    const { entityId: id, mode, reviewing, paused, runId } = useUI()
    const car = frame && observedActor(frame, id)
    const available =
        mode === 'drive' &&
        !reviewing &&
        !paused &&
        runId === run &&
        frame?.run_id === run &&
        car?.kind.endsWith('Vehicle') &&
        car.motion_status === 'Active' &&
        car.control_mode === 'CoreRuleCruise'
    useEffect(() => {
        if (!available) return dismiss()
        const timer = window.setTimeout(dismiss, 15000)
        return () => clearTimeout(timer)
    }, [available, dismiss])
    if (!available) return null
    const menu = document.querySelector('[data-project-menu]')?.getBoundingClientRect()
    return (
        <section className="demo-card demo-handoff">
            <Button
                size="icon-xs"
                variant="ghost"
                className="absolute right-1 top-1"
                aria-label={t('Close')}
                onClick={dismiss}
            >
                <X />
            </Button>
            <div role="status" className="flex flex-wrap items-center gap-x-3 gap-y-1">
                <div className="flex items-center gap-2 font-semibold">
                    <CircleCheck className="size-4 text-primary" />
                    {t('Tour complete')}
                </div>
                <p className="text-muted-foreground">{t('Takeover guide')}</p>
                {createPortal(
                    <p
                        className="pointer-events-none fixed z-50 flex items-center gap-2 rounded-sm border bg-popover px-3 py-2 text-xs text-popover-foreground shadow-md"
                        style={{ left: menu?.left ?? 12, top: (menu?.bottom ?? 36) + 39 }}
                    >
                        <ArrowUp className="size-4 text-primary" />
                        {t('Explore examples')}
                    </p>,
                    document.body,
                )}
            </div>
            <div className="mt-2 flex flex-wrap items-center justify-between gap-x-3 gap-y-2 text-xs">
                {drivingBasics.map(([label, key]) => (
                    <span key={label}>
                        <kbd>{key === 'Space' ? t(key) : key}</kbd>
                        {t(label)}
                    </span>
                ))}
            </div>
        </section>
    )
}

const bar =
    'pointer-events-auto flex items-center gap-1 rounded-sm border bg-popover/95 p-1 text-xs shadow-sm'

function Transfer() {
    const { pending, received, total } = useDownloads()
    if (!pending) return null
    return (
        <span className="absolute top-full mt-1 bg-background/85 px-2 font-mono text-[10px]">
            {downloadSize(received, total)}
        </span>
    )
}

// Apply the same layout to a manual drive and to the guided tour. Only the
// inspector opened by the mode change may close automatically.
function useDriveInspector() {
    const driving = useUI((s) => s.mode === 'drive')
    useEffect(() => {
        if (!driving || !useUI.getState().inspector) return
        const controller = new AbortController()
        let arrival: number | undefined
        const timer = window.setInterval(() => {
            const ui = useUI.getState()
            if (!ui.inspector || ui.mode !== 'drive' || ui.faulted) return cancel()
            if (document.hidden || ui.waitingForView || preparingView(usePreparation.getState())) {
                arrival = undefined
                return
            }
            if (!useCamera.getState().street || !settled()) return
            arrival ??= performance.now()
            if (performance.now() - arrival < 3000) return
            cancel()
            useUI.setState({ inspector: false })
        }, 100)
        function cancel() {
            clearInterval(timer)
            controller.abort()
        }
        const panel = document.getElementById('inspector')
        for (const event of ['pointerdown', 'focusin', 'wheel'])
            panel?.addEventListener(event, cancel, { capture: true, signal: controller.signal })
        panel?.previousElementSibling?.addEventListener('pointerdown', cancel, {
            signal: controller.signal,
        })
        return cancel
    }, [driving])
}

// One pass per page visit. Never override a user's choice after they interact.
export function DemoIntro({
    data,
    onFinish,
}: {
    data: WorkspaceData
    onFinish: (run: string) => void
}) {
    useDriveInspector()
    const { t } = useTranslation()
    const cache = useQueryClient()
    const current = useEffectEvent(() => data)
    const [shot, show] = useState<Shot>()
    const [begin, setBegin] = useState<() => void>()
    const [driveOnly, skip] = useState(false)
    const cancel = useRef<() => void>(undefined)
    const [{ sessionId: home, projectId: city }] = useState(() => {
        const { sessionId, projectId } = useUI.getState()
        return { sessionId, projectId }
    })
    const mode = useUI((s) => s.mode)
    useEffect(() => {
        if (reduceMotion.matches) return
        const controller = new AbortController()
        const { signal } = controller
        function welcome() {
            return new Promise<void>((resolve) => {
                function start() {
                    clearTimeout(timer)
                    signal.removeEventListener('abort', start)
                    setBegin(undefined)
                    resolve()
                }
                const timer = window.setTimeout(start, introMs)
                signal.addEventListener('abort', start, { once: true })
                setBegin(() => start)
            })
        }
        function stop() {
            if (signal.aborted) return
            controller.abort()
            if (recorder.inClip()) recorder.live()
            show(undefined)
            usePreparation.setState({ preload: false })
        }
        cancel.current = stop
        function onInteraction(event: Event) {
            if (event instanceof KeyboardEvent && event.key === 'Tab') return
            if (
                event.target instanceof Element &&
                event.target.closest(
                    '[data-demo-quality], [data-demo-sound], .demo-intro button, .demo-welcome .demo-card',
                )
            )
                return
            stop()
        }
        for (const event of ['pointerdown', 'click', 'keydown', 'wheel', 'visibilitychange'])
            document.addEventListener(event, onInteraction, {
                capture: true,
                passive: true,
                signal,
            })
        if (driveOnly && home && home !== useUI.getState().sessionId) {
            useUI.getState().join(home, city)
            useUI.getState().switchMode('simulate')
        }
        void playTour(cache, current, show, signal, driveOnly, welcome)
            .then((run) => {
                if (run && !signal.aborted) onFinish(run)
            })
            .catch((error) => {
                if (!signal.aborted) report(error)
            })
            .finally(stop)
        return stop
    }, [cache, driveOnly, home, city, onFinish])
    if (begin) return <Welcome start={begin} stop={() => cancel.current?.()} />
    if (!shot) return null
    const index = chapters.indexOf(shot.title)
    const Icon =
        shot.result || shot.title === 'Impact replay'
            ? RotateCcw
            : mode === 'drive'
              ? CarFront
              : mode === 'road'
                ? Waypoints
                : Route
    return (
        <div
            className="demo-intro absolute top-3 flex justify-center pointer-events-none"
            data-epilogue={shot.title === 'After the collision' || undefined}
        >
            {shot.title === 'Follow a car' && mode === 'simulate' && <Transfer />}
            <div className={bar}>
                <Icon className="ml-1 size-3.5 shrink-0 text-primary" />
                <div className="w-36 min-w-0 px-1">
                    <div className="text-center leading-tight" aria-live="polite">
                        {t(shot.title)}
                    </div>
                    <div className="flex gap-0.5 mt-1" aria-hidden>
                        {chapters.map((key, i) => (
                            <span
                                key={key}
                                className={
                                    'h-0.5 grow ' +
                                    (i <= index ? 'bg-primary' : 'bg-muted-foreground/25')
                                }
                            />
                        ))}
                    </div>
                </div>
                {!driveOnly && mode !== 'drive' && (
                    <Button
                        size="xs"
                        variant="ghost"
                        data-skip-drive
                        title={t('Skip to drive')}
                        onClick={() => skip(true)}
                    >
                        <FastForward />
                        <span className="hidden lg:inline">{t('Skip to drive')}</span>
                    </Button>
                )}
                <Button size="xs" variant="outline" onClick={() => cancel.current?.()}>
                    {t('End tour')}
                </Button>
            </div>
            {shot.result && (
                <div className="absolute top-full mt-1 flex gap-3 rounded-sm border bg-popover/95 px-3 py-1 text-xs">
                    {shot.result.min_ttc_s != null && (
                        <span>
                            {t('Shortest predicted collision time')}{' '}
                            <b className="font-mono">{shot.result.min_ttc_s.toFixed(2)} s</b>
                        </span>
                    )}
                    {shot.result.min_pet_s != null && (
                        <span>
                            {t('Time between passages')}{' '}
                            <b className="font-mono">{shot.result.min_pet_s.toFixed(2)} s</b>
                        </span>
                    )}
                </div>
            )}
        </div>
    )
}
