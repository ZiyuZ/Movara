import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { BusFront, Pause, Play, SkipForward, X } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { i18n } from '@/i18n'
import { shotEnded } from '@/lib/exampleTour'
import { reveal } from '@/lib/reveal'
import { changeView, lookAt, setProjection, useCamera } from '@/store/camera'
import { frameBuffer } from '@/store/frameBuffer'
import { preparingView, usePreparation } from '@/store/loading'
import { notify, report } from '@/store/notices'
import { useUI } from '@/store/uiStore'
import { rendered, settled } from '@/store/viewport'
import type { WorkspaceData } from './useWorkspace'
import './exampleTour.css'

type Run = NonNullable<WorkspaceData['presentation']>

// The session is owned by this launch. Camera cuts never reload a project,
// jump the clock, or start a second simulation for the driving segment.
export function ExampleTourPlayer({ data, run }: { data: WorkspaceData; run: Run }) {
    const { t } = useTranslation()
    const { client, stopTour } = data
    const { tour, vehicle, runId } = run
    const [index, show] = useState(-1)
    const paused = useUI(s => s.paused)
    const player = useRef<HTMLElement>(null)
    const actions = useRef<{ drive: () => void; exit: () => void }>(undefined)
    const [ready, setReady] = useState(false)
    const [views] = useState(() => data.active!.viewpoints!)
    const [network] = useState(() => data.network.data)
    useEffect(() => {
        const ui = useUI.getState
        const { outline, inspector, drawer } = ui()
        const controller = new AbortController()
        const { signal } = controller
        let position = -1
        let start = 0
        let transition = false
        let hiddenPause = false
        let started = false
        const ownsRun = () => ui().runId === runId && ui().status === 'connected'
        const playing = () => !signal.aborted && ownsRun()
        function finish(restore = true) {
            if (signal.aborted) return
            controller.abort()
            if (ownsRun()) {
                if (restore && ui().mode === 'simulate') useUI.setState({ outline, inspector, drawer })
                if (hiddenPause || !started) void client.setPaused(false).catch(report)
            }
            stopTour()
        }
        function follow(camera: 'chase' | 'hood', driving = false) {
            if (driving) ui().switchMode('drive')
            useUI.setState({
                outline: false, inspector: false, drawer: false,
                selected: 'entity', entityId: vehicle, junctionId: undefined,
            })
            changeView(camera)
        }
        actions.current = {
            exit: finish,
            drive() {
                if (!playing()) return
                follow('chase', true)
                finish(false)
            },
        }
        function interact(e: Event) {
            if (e instanceof KeyboardEvent && e.key === 'Tab') return
            if (e.target instanceof Node && player.current?.contains(e.target) &&
                !(e instanceof KeyboardEvent && e.key === 'Escape')) return
            finish()
        }
        function visibility() {
            if (!playing() || !started) return
            if (document.hidden && !ui().paused) hiddenPause = true
            else if (!document.hidden && hiddenPause) hiddenPause = false
            else return
            void client.setPaused(hiddenPause).catch(report)
        }
        function next() {
            const shot = tour.shots[++position]
            if (!shot) {
                finish(false)
                return
            }
            transition = true
            const apply = () => {
                if (!playing()) return
                if (shot.wide) useUI.setState({ outline: false, inspector: false, drawer: false })
                if ('camera' in shot) {
                    const view = views.find(v => v.name === shot.camera)!
                    setProjection('3d')
                    lookAt(view.eye, view.target)
                } else follow(shot.follow, shot.drive)
                start = frameBuffer.latest()!.sim_time
                show(position)
            }
            const change = position ? reveal(apply) : Promise.resolve(apply())
            void change.catch(report).finally(() => { transition = false })
        }
        const beginning = performance.now()
        function update() {
            if (signal.aborted || transition) return
            const frame = frameBuffer.latest()
            if (!ownsRun() || ui().faulted || frame?.run_id !== runId || ui().reviewing) {
                finish()
                return
            }
            if (document.hidden) return
            const bus = frame.snapshot.entities.find(e => e.id === vehicle)
            if (!bus || bus.motion_status !== 'Active' || bus.control_mode !== 'CoreRuleCruise') {
                finish()
                return
            }
            if (position === -1) next()
            if (!started) {
                const loading = usePreparation.getState()
                if (ui().waitingForView || loading.overview || preparingView(loading) ||
                    !useCamera.getState().street || !rendered(network) || !settled()) {
                    if (performance.now() - beginning > 120000) {
                        notify('warning', i18n.t('Tour interrupted'))
                        finish()
                    }
                    return
                }
                started = true
                setReady(true)
                void client.setPaused(false).catch(error => {
                    if (playing()) { report(error); finish() }
                })
                return
            }
            if (!ui().paused && shotEnded(tour.shots[position], frame.sim_time - start, bus)) next()
        }
        for (const event of ['pointerdown', 'wheel', 'keydown']) {
            document.addEventListener(event, interact, { signal, capture: true, passive: true })
        }
        document.addEventListener('visibilitychange', visibility, { signal })
        const timer = window.setInterval(update, 80)
        signal.addEventListener('abort', () => clearInterval(timer), { once: true })
        update()
        return () => controller.abort()
    }, [client, network, runId, stopTour, tour, vehicle, views])
    if (index < 0 || !ready) return null
    const shot = tour.shots[index]
    const pause = t(paused ? 'Play' : 'Pause')
    return (
        <section ref={player} className="example-tour" aria-label={t('Guided tour')}>
            <BusFront className="size-5 text-primary" aria-hidden />
            <div className="example-caption">
                <div className="example-progress" aria-hidden>
                    {tour.shots.map((s, i) => (
                        <i key={s.title} data-current={i === index} data-played={i < index} />
                    ))}
                </div>
                <span role="status">{t(shot.title)}</span>
            </div>
            <Button variant="ghost" size="icon-xs" aria-label={pause} title={pause}
                onClick={() => void client.setPaused(!paused).catch(report)}>
                {paused ? <Play /> : <Pause />}
            </Button>
            <Button variant="ghost" size="icon-xs" aria-label={t('Skip to drive')}
                title={t('Skip to drive')} onClick={() => actions.current?.drive()}>
                <SkipForward />
            </Button>
            <Button variant="ghost" size="icon-xs" aria-label={t('Exit tour')}
                title={t('Exit tour') + ' (Esc)'} onClick={() => actions.current?.exit()}>
                <X />
            </Button>
        </section>
    )
}
