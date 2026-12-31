import { prefetchStreet } from './prefetch'
import { reduceMotion } from '@/lib/reveal'
import { harborAvenue } from '@/lib/examples'
import { useEffect, useEffectEvent, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import {
    Bike,
    CircleCheck,
    CircleGauge,
    FlaskConical,
    Footprints,
    Moon,
    RotateCcw,
    Route,
    X,
} from 'lucide-react'
import { Welcome, TourGuide, introMs } from './TourGuide'
import { restartTour, useTourRequest, type TourWorkspace } from './restart'
import { Button } from '@/components/ui/button'
import { changeView, selectEntity, useCamera } from '@/store/camera'
import { downloadSize } from '@/lib/bytes'
import { useDownloads } from '@/store/downloads'
import { useQueryClient } from '@tanstack/react-query'
import { preparingView, usePreparation } from '@/store/loading'
import { recorder } from '@/store/recorder'
import { useUI } from '@/store/uiStore'
import { settled } from '@/store/viewport'
import { playTour, type Shot } from './tour'
import { report } from '@/store/notices'
import { submit } from '@/shell/Interventions'
import { useFrameInfo, type WorkspaceData } from '@/shell/useWorkspace'
import { drivingBasics } from '@/shell/DrivingKeys'
import { observedActor } from '@/viewport/pose'

export function DemoHandoff({
    data,
    run,
    dismiss,
}: {
    data: WorkspaceData
    run: string
    dismiss: () => void
}) {
    const { t } = useTranslation()
    const frame = useFrameInfo()
    const [hovering, setHovering] = useState(false)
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
        if (hovering) return
        const timer = window.setTimeout(dismiss, 24000)
        return () => clearTimeout(timer)
    }, [available, hovering, dismiss])
    if (!available || !frame || !car) return null

    const cyclist = frame.snapshot.entities.find(
        (e) => e.kind === 'Cyclist' && e.motion_status === 'Active',
    )
    const pedestrian = frame.snapshot.entities.find(
        (e) => e.kind === 'Pedestrian' && e.motion_status === 'Active',
    )

    function takeOver(entityId: number, switchChase = false) {
        selectEntity(entityId)
        if (switchChase) changeView('chase')
        submit(data, {
            SetEgoControlMode: { entity_id: entityId, mode: 'ExternalControl' },
        })
        dismiss()
    }

    function openScene(file: string, nextMode: 'drive' | 'traffic' | 'road') {
        dismiss()
        data.sample(file, nextMode)
    }

    return (
        <section
            className="demo-card demo-handoff"
            onMouseEnter={() => setHovering(true)}
            onMouseLeave={() => setHovering(false)}
        >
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
                <div className="flex items-center gap-1.5 font-semibold">
                    <CircleCheck className="size-4 text-primary" />
                    {t('Tour complete')}
                </div>
                <Button size="xs" variant="outline" onClick={restartTour} className="ml-auto">
                    <RotateCcw />
                    {t('Replay tour')}
                </Button>
            </div>
            <div className="demo-handoff-actions">
                <Button
                    size="xs"
                    onMouseDown={(e) => e.preventDefault()}
                    onClick={(e) => {
                        e.currentTarget.blur()
                        takeOver(car.id)
                    }}
                >
                    <CircleGauge />
                    {t('Take over now')}
                </Button>
                <Button
                    size="xs"
                    variant="outline"
                    disabled={!cyclist}
                    onMouseDown={(e) => e.preventDefault()}
                    onClick={(e) => {
                        e.currentTarget.blur()
                        if (cyclist) takeOver(cyclist.id, true)
                    }}
                >
                    <Bike />
                    {t('Try cycling')}
                </Button>
                <Button
                    size="xs"
                    variant="outline"
                    disabled={!pedestrian}
                    onMouseDown={(e) => e.preventDefault()}
                    onClick={(e) => {
                        e.currentTarget.blur()
                        if (pedestrian) takeOver(pedestrian.id, true)
                    }}
                >
                    <Footprints />
                    {t('Try walking')}
                </Button>
            </div>
            <div className="demo-handoff-scenes">
                <span className="text-[11px] text-muted-foreground">{t('More scenes')}</span>
                <Button
                    size="xs"
                    variant="ghost"
                    onClick={() => openScene('XinjiekouSquare', 'drive')}
                >
                    <Moon />
                    {t('Xinjiekou at night')}
                </Button>
                <Button
                    size="xs"
                    variant="ghost"
                    onClick={() => openScene('ConflictLab', 'traffic')}
                >
                    <FlaskConical />
                    Conflict Lab
                </Button>
                <Button
                    size="xs"
                    variant="ghost"
                    onClick={() => openScene('RoadLab', 'road')}
                >
                    <Route />
                    Road Lab
                </Button>
            </div>
            <div className="mt-2 flex flex-wrap items-center justify-between gap-x-3 gap-y-1.5 border-t border-border pt-2 text-xs">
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
    const { pass, jumpToken, startChapter } = useTourRequest()
    const prevPass = useRef(0)
    const cancel = useRef<(jump?: boolean) => void>(undefined)
    const touring = !!shot
    useEffect(() => {
        if (touring) return prefetchStreet()
    }, [touring])
    const [home] = useState<TourWorkspace>(() => {
        // A direct example opens without a tour session. Only Replay tour
        // should allocate a fresh Harbor Avenue in that case.
        const session = useUI.getState().sessionId
        return session && data.active && data.example === harborAvenue
            ? { harbor: data.active.project_id, revision: data.active.revision, session }
            : {}
    })
    const mode = useUI((s) => s.mode)
    useEffect(() => {
        const restart = pass > prevPass.current
        prevPass.current = pass
        const jumped = jumpToken > 0 && !restart
        if (!pass && !jumpToken && (!home.harbor || reduceMotion.matches)) return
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
        void playTour(
            cache,
            current,
            show,
            signal,
            home,
            restart,
            startChapter,
            jumped,
            welcome,
        )
            .then((run) => {
                if (run && !signal.aborted) onFinish(run)
            })
            .catch((error) => {
                if (!signal.aborted) report(error)
            })
            .finally(stop)
        return () => stop()
    }, [cache, home, jumpToken, onFinish, pass, startChapter])
    if (begin) return <Welcome start={begin} stop={() => cancel.current?.()} />
    if (!shot) return null
    return (
        <>
            <TourGuide shot={shot} stop={(jump) => cancel.current?.(jump)} />
            {shot.title === 'Follow a car' && mode === 'simulate' && <Transfer />}
        </>
    )
}
