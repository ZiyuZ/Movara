import { rewind, type TourChapter, type TourWorkspace } from './restart'
import { saveData } from './prefetch'
import { spotlight } from './spotlight'
import { setAfterCrash, setDoorScene } from '@/store/afterCrash'
import { usePreferences } from '@/store/preferences'
import { reveal } from '@/lib/reveal'
import type { QueryClient } from '@tanstack/react-query'
import * as api from '@/api/http'
import type { Frame, LayoutEdit, NetworkView, ProjectInfo, TrialResult, Vec3 } from '@/generated'
import { i18n } from '@/i18n'
import type { WorkspaceData } from '@/shell/useWorkspace'
import {
    lookAt,
    changeView,
    navigate,
    selectJunction,
    setProjection,
    useCamera,
} from '@/store/camera'
import { frameBuffer } from '@/store/frameBuffer'
import { preparingView, usePreparation } from '@/store/loading'
import { recorder } from '@/store/recorder'
import { useUI } from '@/store/uiStore'
import { rendered, settled } from '@/store/viewport'
import { useSignalPreview } from '@/traffic/signalPreview'

export const chapters = [
    {
        name: 'Road design',
        shots: [
            'Live traffic',
            'Draw the main road',
            'Connect a side street',
            'Add lanes and cycle tracks',
        ],
    },
    {
        name: 'Traffic planning',
        shots: ['Route a left turn', 'Preview the signal cycle', 'Run the intersection'],
    },
    {
        name: 'On the road',
        shots: ['Follow a car', 'Daytime cruise', 'Drive in rain', 'Night drive', 'Drive in fog'],
    },
    {
        name: 'Safety analysis',
        shots: [
            'Inspect a conflict event',
            'Pedestrian crossing',
            'Half-speed replay',
            'Hard braking',
            'Rear-end collision',
            'Impact replay',
            'After the collision',
        ],
    },
] as const
export type Shot = {
    title: (typeof chapters)[number]['shots'][number]
    result?: TrialResult
    trace?: Vec3[]
    closingSpeed?: number
}

const ui = useUI.getState
const dt = 0.05

function ensurePanels() {
    // Keep wide-screen panels visible during guided spotlights without touching persisted movara.layout.
    if (window.innerWidth > 760)
        useUI.setState({ outline: true, inspector: true, drawer: false })
}

// Every step uses the normal editor and worker. Stopping the tour leaves a usable
// project at its current revision, including the road and traffic undo histories.
export async function playTour(
    cache: QueryClient,
    current: () => WorkspaceData,
    show: (shot: Shot) => void,
    signal: AbortSignal,
    home: TourWorkspace,
    restart: boolean,
    startChapter: TourChapter,
    jumped: boolean,
    welcome: () => Promise<void>,
) {
    if (restart && startChapter === 0) await rewind(cache, home, signal)
    signal.throwIfAborted()
    const { harbor, session: original } = home
    if (!harbor || !original) return
    async function wait(ms: number) {
        await new Promise<void>((resolve) => setTimeout(resolve, ms))
        signal.throwIfAborted()
    }
    async function until(ready: () => boolean) {
        const start = performance.now()
        while (!ready()) {
            if (ui().faulted || performance.now() - start > 90000)
                throw Error(i18n.t('Tour interrupted'))
            await wait(70)
        }
        signal.throwIfAborted()
    }
    const connected = () =>
        ui().status === 'connected' && frameBuffer.latest()?.session_id === ui().sessionId
    const ready = () =>
        !!settled() && !ui().waitingForView && !preparingView(usePreparation.getState())
    const street = () => connected() && useCamera.getState().street && ready()
    async function afterViewChange() {
        // Let React commit and the scene submit a frame before testing readiness.
        await new Promise(requestAnimationFrame)
        await new Promise(requestAnimationFrame)
        await until(() => street() && !usePreparation.getState().effect)
    }
    async function watch(title: Shot['title'], ms: number) {
        show({ title })
        // Do not spend the shot's dwell time on a lazy panel mount or first paint.
        await new Promise<number>((resolve) => requestAnimationFrame(resolve))
        await wait(ms)
    }
    async function dissolve(update: () => void) {
        await reveal(() => {
            if (!signal.aborted) update()
        })
        signal.throwIfAborted()
    }
    function join(frame: Frame, view: NetworkView) {
        cache.setQueryData(['session-view', frame.session_id], view)
        ui().join(frame.session_id, frame.project_id)
        void cache.invalidateQueries({ queryKey: ['sessions'] })
    }

    // Ensure Harbor Avenue is active and connected before starting or jumping chapters.
    if (ui().projectId !== harbor || ui().sessionId !== original) {
        ui().switchMode('simulate')
        ui().join(original, harbor)
        ensurePanels()
        setProjection('2d')
    } else if (ui().mode !== 'simulate' && startChapter < 2) {
        ui().switchMode('simulate')
        ensurePanels()
        setProjection('2d')
    }

    await until(
        () =>
            connected() &&
            ready() &&
            current().active?.project_id === harbor &&
            rendered(current().network.data) &&
            !document.hidden,
    )
    const city = current().network.data!
    const sunshine = frameBuffer.latest()!.snapshot.environment

    if (startChapter === 0) {
        if (!restart && !jumped) await welcome()
        signal.throwIfAborted()
        ensurePanels()
        await watch('Live traffic', 1300)
        show({ title: 'Draw the main road' })
        await spotlight('road', signal)
        await workshop(false)
        signal.throwIfAborted()
        await dissolve(() => ui().join(original, harbor))
        await until(() => connected() && rendered(city))
    } else if (startChapter === 1) {
        await workshop(true)
        signal.throwIfAborted()
        await dissolve(() => ui().join(original, harbor))
        await until(() => connected() && rendered(city))
    }

    const experiments: string[] = []
    async function experiment(project_id: string, plan_index: number) {
        const frame = await api.createSession({ project_id, plan_index, mode: 'realtime', dt })
        experiments.push(frame.session_id)
        signal.throwIfAborted()
        return frame
    }
    try {
        await drive(harbor, original, startChapter === 3)
        if (ui().sessionId !== original) await dissolve(() => ui().join(original, harbor))
        await afterViewChange()
        return frameBuffer.latest()?.run_id
    } finally {
        setDoorScene()
        // Keep a run the visitor stopped to explore. All other trials are private to the tour.
        for (const id of experiments) {
            if (ui().sessionId === id) continue
            await api.deleteSession(id)
            cache.removeQueries({ queryKey: ['session-view', id] })
        }
        if (experiments.length) void cache.invalidateQueries({ queryKey: ['sessions'] })
    }

    async function workshop(skipRoadBuild: boolean) {
        let info = await api.loadProject({ blank: { name: i18n.t('Intersection workshop') } })
        const id = info.project_id
        const scratch: NonNullable<TourWorkspace['workshop']> = {
            id,
            revision: info.revision,
            traffic: 0,
        }
        home.workshop = scratch
        function publish() {
            cache.setQueryData<ProjectInfo[]>(['projects'], (list) => [
                ...(list ?? []).filter((p) => p.project_id !== id),
                info,
            ])
        }
        const visible = () =>
            current().active?.project_id === id &&
            current().road.state?.revision === info.revision &&
            rendered(current().network.data)
        async function edit(edits: LayoutEdit[], title?: Shot['title'], silent = false) {
            signal.throwIfAborted()
            const update = await api.editRoads(id, {
                revision: info.revision,
                edits,
                preview: false,
            })
            info = update.info
            scratch.revision = info.revision
            const view = await api.getNetworkView(id)
            await cache.cancelQueries({ queryKey: ['projects'] })
            cache.setQueryData(['network', id, info.revision], view)
            cache.setQueryData(['road', id, info.revision], update.state)
            if (silent) {
                publish()
                return update.state
            }
            await reveal(() => {
                publish()
                if (!signal.aborted && title) show({ title })
            }, edits)
            await until(visible)
            return update.state
        }
        async function draw(x: number, y: number, title: Shot['title']) {
            const trace = [
                { x: -x, y: -y, z: 0 },
                { x, y, z: 0 },
            ]
            show({ title, trace })
            await wait(980)
            return edit(
                [
                    {
                        kind: 'draw_road',
                        start: [-x, -y],
                        end: [x, y],
                        counts: [1, 1],
                        crossing: true,
                        target: null,
                        through: null,
                    },
                ],
                title,
            )
        }

        let junction
        if (skipRoadBuild) {
            show({ title: 'Route a left turn' })
            const first = await edit(
                [
                    {
                        kind: 'draw_road',
                        start: [-100, 0],
                        end: [100, 0],
                        counts: [1, 1],
                        crossing: true,
                        target: null,
                        through: null,
                    },
                ],
                undefined,
                true,
            )
            const cross = await edit(
                [
                    {
                        kind: 'draw_road',
                        start: [0, -72],
                        end: [0, 72],
                        counts: [1, 1],
                        crossing: true,
                        target: null,
                        through: null,
                    },
                ],
                undefined,
                true,
            )
            junction = cross.junctions[0]
            await edit(
                [
                    { kind: 'road_lanes', id: first.roads[0].id, forward: 2, reverse: 2 },
                    {
                        kind: 'road_cycleways',
                        id: first.roads[0].id,
                        left: 2,
                        right: 2,
                        median_guardrail: true,
                        bike_guardrail: true,
                    },
                    { kind: 'junction_control', id: junction.id, control: 'signals' },
                ],
                undefined,
                true,
            )
            ui().project(id)
        } else {
            await cache.cancelQueries({ queryKey: ['projects'] })
            await dissolve(() => {
                publish()
                ui().switchMode('road')
                ensurePanels()
                ui().project(id)
            })
            await until(visible)
            await spotlight('draw', signal)
            current().road.setTool('draw')
            const first = await draw(100, 0, 'Draw the main road')
            await wait(950)
            const cross = await draw(0, 72, 'Connect a side street')
            junction = cross.junctions[0]
            current().road.setTool('select')
            current().road.junctionAt(junction.index)
            // Keep the map registered until the new road has unfolded.
            await wait(550)
            navigate('focus')
            await wait(1150)
            const main = first.roads[0].id
            show({ title: 'Add lanes and cycle tracks' })
            current().road.pick(first.roads[0])
            await spotlight('section', signal)
            const widened = await edit([
                { kind: 'road_lanes', id: main, forward: 2, reverse: 2 },
                {
                    kind: 'road_cycleways',
                    id: main,
                    left: 2,
                    right: 2,
                    median_guardrail: true,
                    bike_guardrail: true,
                },
                { kind: 'junction_control', id: junction.id, control: 'signals' },
            ])
            current().road.pick(widened.roads[0])
            navigate('focus', junction.center, 74)
            await wait(1550)
        }

        const options = await api.getTrafficPlans(id)
        const entry = options.entries.find((l) => l.start.x < -90 && l.key.lane_id === -1)
        const exit = options.exits.find((l) => l.end.y > 60)
        if (!entry || !exit) throw Error(i18n.t('Tour interrupted'))
        const flow = {
            entry: entry.key,
            exit: exit.key,
            rate: 720,
            policy: 'fixed' as const,
            start_s: 0,
            keep: true,
            generated: false,
            name: i18n.t('West to north'),
        }
        // Open east–west first. The lead vehicle is already near the stop line,
        // so the live turn follows exactly the route that was just highlighted.
        const timing = options.default_timing
        const plan = {
            ...options.template,
            name: i18n.t('Morning traffic'),
            cars: 7,
            timings: {
                [junction.index]: {
                    ...timing,
                    offset_s: timing.ew_green_s + timing.yellow_s + timing.all_red_s,
                },
            },
            population: {
                ...options.template.population,
                vehicles: [
                    {
                        name: flow.name,
                        start: { key: entry.key, x: -14, y: entry.start.y },
                        speed_mps: 8,
                        exit: exit.key,
                        curb_stop: null,
                    },
                ],
            },
            flows: [flow],
        }
        signal.throwIfAborted()
        const traffic = await api.putTrafficPlans(id, {
            version: options.version,
            plans: { active: 0, plans: [plan] },
        })
        scratch.traffic = traffic.version.traffic_revision
        cache.setQueryData(['traffic', id, info.revision], traffic)
        signal.throwIfAborted()
        show({ title: 'Route a left turn' })
        if (!skipRoadBuild) await spotlight('traffic', signal)
        await dissolve(() => {
            ui().switchMode('traffic')
            ensurePanels()
        })
        await until(() => current().traffic.plan?.name === plan.name)
        await spotlight('flow', signal)
        current().traffic.inspect(0)
        await until(() => !!current().traffic.preview.data?.reachable)
        await until(ready)
        show({ title: 'Route a left turn', trace: current().traffic.preview.data?.points })
        await wait(1650)
        show({ title: 'Preview the signal cycle' })
        selectJunction(junction.index, 2)
        await until(() => !!useSignalPreview.getState().lights)
        await spotlight('cycle', signal)
        useSignalPreview.getState().playCycle?.(timing.ns_green_s - 3, 4)
        await wait(2900)
        show({ title: 'Run the intersection' })
        await spotlight('run', signal)
        const frame = await api.createSession({ project_id: id, mode: 'realtime', dt })
        scratch.session = frame.session_id
        signal.throwIfAborted()
        await dissolve(() => {
            join(frame, current().network.data!)
            ui().switchMode('simulate')
            ensurePanels()
            setProjection('2d')
        })
        await until(connected)
        navigate('focus', junction.center, 66)
        await until(() => (frameBuffer.latest()?.sim_time ?? 0) >= 4.8)
    }

    async function inspectConflictLab() {
        show({ title: 'Inspect a conflict event' })
        const list = await api.projects()
        signal.throwIfAborted()
        let info =
            (home.conflict && list.find((p) => p.project_id === home.conflict)) ||
            list.find((p) => p.name === 'Conflict Lab')
        if (!info) {
            info = await api.loadProject({ path: 'assets/maps/ConflictLab.movara.json' })
            signal.throwIfAborted()
            await cache.cancelQueries({ queryKey: ['projects'] })
            cache.setQueryData<ProjectInfo[]>(['projects'], (prev) => [
                ...(prev ?? list).filter((p) => p.project_id !== info!.project_id),
                info!,
            ])
        }
        home.conflict = info.project_id
        const [view, initialPlans] = await Promise.all([
            api.getNetworkView(info.project_id),
            api.getTrafficPlans(info.project_id),
        ])
        signal.throwIfAborted()
        let plans = initialPlans
        const eventIndex = plans.plans.plans.findIndex((p) => p.events.length > 0)
        if (eventIndex >= 0 && plans.plans.active !== eventIndex) {
            plans = await api.putTrafficPlans(info.project_id, {
                version: plans.version,
                plans: { ...plans.plans, active: eventIndex },
            })
            signal.throwIfAborted()
        }
        cache.setQueryData(['network', info.project_id, info.revision], view)
        cache.setQueryData(['traffic', info.project_id, info.revision], plans)
        await dissolve(() => {
            ui().project(info!.project_id)
            ui().switchMode('traffic')
            ensurePanels()
        })
        await until(
            () =>
                current().active?.project_id === info!.project_id &&
                !!current().traffic.plan &&
                rendered(current().network.data),
        )
        const activePlan = current().traffic.plan
        const sampleEvent = activePlan?.events[0]
        if (sampleEvent) {
            await spotlight('event', signal)
            current().traffic.openEvent(sampleEvent)
            await wait(1700)
            current().traffic.inspect()
            await wait(250)
        }
        await spotlight('study', signal)
        await wait(650)
    }

    async function drive(harbor: string, original: string, safetyOnly: boolean) {
        const { plans, version, weather } = await api.getTrafficPlans(harbor)
        signal.throwIfAborted()
        if (!saveData()) usePreparation.setState({ preload: true })

        if (!safetyOnly) {
            // Pick out the same vehicle on the map before the continuous street descent.
            const ego = frameBuffer.latest()?.ego_entity_id
            if (ego != null) useUI.setState({ entityId: ego, selected: 'entity' })
            await watch('Follow a car', startChapter === 2 ? 250 : 850)
            if (startChapter < 2) await spotlight('drive', signal)
            ui().switchMode('drive')
            await until(street)
            await watch('Daytime cruise', 3300)
            await spotlight('hood', signal)
            for (const [title, view, preset] of [
                ['Drive in rain', 'hood', 'Rain'],
                ['Night drive', 'chase', 'Night'],
                ['Drive in fog', 'hood', 'Fog'],
            ] as const) {
                // Finish the camera move before changing visibility and wet optics.
                changeView(view)
                await afterViewChange()
                show({ title })
                if (preset === 'Rain') await spotlight('weather', signal)
                await current().client.submit({ SetEnvironment: { environment: weather[preset] } })
                await afterViewChange()
                await wait(3000)
            }
            await current().client.submit({ SetEnvironment: { environment: sunshine } })
            signal.throwIfAborted()
        }

        // Introduce Conflict Lab's event orchestration & safety study with focused spotlights.
        await inspectConflictLab()
        signal.throwIfAborted()

        // Return to Harbor Avenue street view for live safety replays.
        const index = plans.plans.findIndex((p) => p.events.some((e) => e.id === 'walk-cross'))
        if (index < 0) {
            await dissolve(() => {
                ui().join(original, harbor)
                ui().switchMode('drive')
            })
            return
        }
        const steps = 130
        const result = await api.safetyTrial(
            harbor,
            {
                version,
                plan_index: index,
                seed: plans.plans[index].seed,
                steps,
                dt,
                threshold_s: 1.5,
            },
            signal,
        )
        signal.throwIfAborted()
        const trial = await experiment(harbor, index)
        show({ title: 'Pedestrian crossing' })
        await dissolve(() => {
            join(trial, city)
            ui().switchMode('drive')
        })
        await until(() => connected() && frameBuffer.latest()!.tick >= steps && street())
        const peak = (result.critical_tick ?? 40) * dt
        // From above the crossing, the gap between the bumper and pedestrian is visible.
        const start = trial.snapshot.entities.find((e) => e.id === trial.ego_entity_id)
        const pedestrian = frameBuffer
            .latest()
            ?.snapshot.entities.find((e) => e.id === result.other_id)
        if (start && pedestrian) {
            const x = start.pose.position.x
            const { y, z } = pedestrian.pose.position
            await dissolve(() => {
                show({ title: 'Half-speed replay', result })
                lookAt({ x: x - 11, y: y - 13, z: z + 19 }, { x, y: y - 9, z })
                recorder.replayWindow(Math.max(0, peak - 0.45), peak + 2.05)
            })
        }
        await until(() => !recorder.inClip())
        const braking = plans.plans.findIndex((p) => p.events.some((e) => e.id === 'lead-brake'))
        if (braking >= 0) {
            const run = await experiment(harbor, braking)
            setDoorScene(run.run_id)
            show({ title: 'Hard braking' })
            await dissolve(() => join(run, city))
            // Use the actual contact, never a scripted crash time. If the cars
            // avoided contact (e.g. after editing the plan), skip the crash shot.
            await until(
                () => street() && (!!frameBuffer.impact() || frameBuffer.latest()!.sim_time > 7),
            )
            const impact = frameBuffer.impact()
            if (impact) {
                show({ title: 'Rear-end collision' })
                await wait(1600)
                await until(() => frameBuffer.latest()!.sim_time >= impact.time_s + 0.9)
                const { x, y, z } = impact.first_position
                await dissolve(() => {
                    show({ title: 'Impact replay', closingSpeed: impact.relative_speed_mps })
                    lookAt({ x: x - 12, y: y - 6, z: z + 7 }, { x, y: y - 1, z })
                    recorder.replayWindow(impact.time_s - 1.7, impact.time_s + 0.9)
                })
                await until(() => !recorder.inClip())
                // A short visual epilogue, confined to the two stopped drivers.
                signal.throwIfAborted()
                const frame = frameBuffer.latest()!
                const car = (id: number) =>
                    frame.snapshot.entities.find(
                        (e) => e.id === id && e.kind.endsWith('Vehicle') && e.speed < 0.1,
                    )
                const first = car(impact.first),
                    second = car(impact.second)
                if (first && second && usePreferences.getState().modelQuality !== 'geometry') {
                    const { yaw } = first.pose
                    const dx = Math.cos(yaw),
                        dy = Math.sin(yaw)
                    const ahead =
                        (impact.second_position.x - x) * dx + (impact.second_position.y - y) * dy >
                        0
                    const mx = (impact.second_position.x + x) / 2
                    const my = (impact.second_position.y + y) / 2
                    try {
                        await dissolve(() => {
                            lookAt(
                                { x: mx - 6 * dy - dx, y: my + 6 * dx - dy, z: z + 1.8 },
                                { x: mx - dy, y: my + dx, z: z + 1 },
                            )
                            show({ title: 'After the collision' })
                            setAfterCrash({
                                run: frame.run_id,
                                rear: ahead ? first.id : second.id,
                                front: ahead ? second.id : first.id,
                                start: performance.now(),
                            })
                        })
                        const end = performance.now() + 8600
                        await until(() => performance.now() >= end)
                    } finally {
                        setAfterCrash()
                    }
                }
            }
        }
    }
}
