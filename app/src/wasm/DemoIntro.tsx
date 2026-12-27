import { prefetchStreet } from './prefetch'
import { reduceMotion } from '@/lib/reveal'
import { useEffect, useEffectEvent, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { CircleCheck, RotateCcw, X } from 'lucide-react'
import { Welcome, TourGuide, introMs } from './TourGuide'
import { restartTour, useTourRequest, type TourWorkspace } from './restart'
import { Button } from '@/components/ui/button'
import { useCamera } from '@/store/camera'
import { downloadSize } from '@/lib/bytes'
import { useDownloads } from '@/store/downloads'
import { useQueryClient } from '@tanstack/react-query'
import { preparingView, usePreparation } from '@/store/loading'
import { recorder } from '@/store/recorder'
import { useUI } from '@/store/uiStore'
import { settled } from '@/store/viewport'
import { playTour, type Shot } from './tour'
import { report } from '@/store/notices'
import { useFrameInfo, type WorkspaceData } from '@/shell/useWorkspace'
import { drivingBasics } from '@/shell/DrivingKeys'
import { observedActor } from '@/viewport/pose'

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
                <Button size="sm" onClick={restartTour} className="ml-auto">
                    <RotateCcw />
                    {t('Replay tour')}
                </Button>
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

function Transfer() {
    const { pending, received, total } = useDownloads()
    if (!pending) return null
    return <span className="tour-download">{downloadSize(received, total)}</span>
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

// Manual replay reuses the same workspace and cancels the previous timeline.
export function DemoIntro({
    data,
    onFinish,
}: {
    data: WorkspaceData
    onFinish: (run: string) => void
}) {
    useDriveInspector()
    const cache = useQueryClient()
    const current = useEffectEvent(() => data)
    const [shot, show] = useState<Shot>()
    const [begin, setBegin] = useState<() => void>()
    const { pass, driveOnly } = useTourRequest()
    const cancel = useRef<(jump?: boolean) => void>(undefined)
    const touring = !!shot
    useEffect(() => {
        if (touring) return prefetchStreet()
    }, [touring])
    const [home] = useState<TourWorkspace>(() => ({
        harbor: data.active!.project_id,
        revision: data.active!.revision,
        session: useUI.getState().sessionId!,
    }))
    const mode = useUI((s) => s.mode)
    useEffect(() => {
        if (!pass && reduceMotion.matches) return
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
        function stop(jump = false) {
            if (signal.aborted) return
            controller.abort()
            if (recorder.inClip()) recorder.live()
            if (!jump) show(undefined)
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
        if (driveOnly && home.session !== useUI.getState().sessionId) {
            useUI.getState().join(home.session, home.harbor)
            useUI.getState().switchMode('simulate')
        }
        void playTour(cache, current, show, signal, home, pass > 0, driveOnly, welcome)
            .then((run) => {
                if (run && !signal.aborted) onFinish(run)
            })
            .catch((error) => {
                if (!signal.aborted) report(error)
            })
            .finally(stop)
        return () => stop()
    }, [cache, driveOnly, home, pass, onFinish])
    if (begin) return <Welcome start={begin} stop={() => cancel.current?.()} />
    if (!shot) return null
    return (
        <>
            <TourGuide shot={shot} stop={(jump) => cancel.current?.(jump)} />
            {shot.title === 'Follow a car' && mode === 'simulate' && <Transfer />}
        </>
    )
}
