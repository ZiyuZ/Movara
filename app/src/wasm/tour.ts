import type { QueryClient } from '@tanstack/react-query'
import * as api from '@/api/http'
import type { Frame, LayoutEdit, NetworkView, ProjectInfo, TrialResult } from '@/generated'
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
    'Live traffic',
    'Draw the main road',
    'Connect a side street',
    'Add lanes and cycle tracks',
    'Route a left turn',
    'Preview the signal cycle',
    'Run the intersection',
    'Follow a car',
    'Daytime cruise',
    'Drive in rain',
    'Night drive',
    'Drive in fog',
    'Pedestrian crossing',
    'Half-speed replay',
] as const
export type Shot = { title: (typeof chapters)[number]; result?: TrialResult }

const ui = useUI.getState
const dt = 0.05

// Every step uses the normal editor and worker. Stopping the tour leaves a usable
// project at its current revision, including the road and traffic undo histories.
export async function playTour(
    cache: QueryClient,
    current: () => WorkspaceData,
    show: (shot: Shot) => void,
    signal: AbortSignal,
    driveOnly: boolean,
) {
    const { projectId: harbor, sessionId: original } = ui()
    if (!harbor || !original || ui().mode !== 'simulate') return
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
    async function watch(title: Shot['title'], ms: number) {
        show({ title })
        // Do not spend the shot's dwell time on a lazy panel mount or first paint.
        await new Promise<number>((resolve) => requestAnimationFrame(resolve))
        await wait(ms)
    }
    function join(frame: Frame, view: NetworkView) {
        cache.setQueryData(['session-view', frame.session_id], view)
        ui().join(frame.session_id, frame.project_id)
        void cache.invalidateQueries({ queryKey: ['sessions'] })
    }

    await until(() => connected() && ready() && !!current().network.data && !document.hidden)
    const city = current().network.data!
    const sunshine = frameBuffer.latest()!.snapshot.environment
    if (!driveOnly) {
        await watch('Live traffic', 2000)
        await workshop()
        signal.throwIfAborted()
        ui().join(original, harbor)
        await until(() => connected() && rendered(city))
    }
    await drive(harbor, original)

    async function workshop() {
        let info = await api.loadProject({ blank: { name: i18n.t('Intersection workshop') } })
        const id = info.project_id
        async function edit(edits: LayoutEdit[]) {
            signal.throwIfAborted()
            const update = await api.editRoads(id, {
                revision: info.revision,
                edits,
                preview: false,
            })
            info = update.info
            const view = await api.getNetworkView(id)
            await cache.cancelQueries({ queryKey: ['projects'] })
            cache.setQueryData(['network', id, info.revision], view)
            cache.setQueryData(['road', id, info.revision], update.state)
            cache.setQueryData<ProjectInfo[]>(['projects'], (list) => [
                ...(list ?? []).filter((p) => p.project_id !== id),
                info,
            ])
            signal.throwIfAborted()
            return update.state
        }
        const draw = (x: number, y: number): LayoutEdit => ({
            kind: 'draw_road',
            start: [-x, -y],
            end: [x, y],
            counts: [1, 1],
            crossing: true,
            target: null,
            through: null,
        })
        const first = await edit([draw(100, 0)])
        ui().switchMode('road')
        ui().project(id)
        const visible = () =>
            current().active?.project_id === id &&
            current().road.state?.revision === info.revision &&
            rendered(current().network.data)
        await until(visible)
        current().road.pick(first.roads[0])
        await watch('Draw the main road', 1600)
        const cross = await edit([draw(0, 72)])
        await until(visible)
        const junction = cross.junctions[0]
        current().road.junctionAt(junction.index, true)
        await watch('Connect a side street', 1850)
        const main = first.roads[0].id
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
        await until(visible)
        current().road.pick(widened.roads[0])
        navigate('focus', junction.center, 74)
        await watch('Add lanes and cycle tracks', 2300)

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
        cache.setQueryData(['traffic', id, info.revision], traffic)
        signal.throwIfAborted()
        ui().switchMode('traffic')
        await until(() => current().traffic.plan?.name === plan.name)
        current().traffic.inspect(0)
        await until(() => !!current().traffic.preview.data?.reachable)
        await watch('Route a left turn', 2550)
        selectJunction(junction.index, 2)
        await until(() => !!useSignalPreview.getState().lights)
        useSignalPreview.getState().playCycle?.(timing.ns_green_s - 3, 4)
        await watch('Preview the signal cycle', 3400)
        const frame = await api.createSession({ project_id: id, mode: 'realtime', dt })
        signal.throwIfAborted()
        join(frame, current().network.data!)
        ui().switchMode('simulate')
        setProjection('2d')
        await until(connected)
        navigate('focus', junction.center, 66)
        show({ title: 'Run the intersection' })
        await until(() => (frameBuffer.latest()?.sim_time ?? 0) >= 4.8)
    }
    async function drive(harbor: string, original: string) {
        const { plans, version, weather } = await api.getTrafficPlans(harbor)
        signal.throwIfAborted()
        const connection = 'connection' in navigator ? navigator.connection : undefined
        if (!(
            connection &&
            typeof connection === 'object' &&
            'saveData' in connection &&
            connection.saveData
        ))
            usePreparation.setState({ preload: true })
        await watch('Follow a car', driveOnly ? 250 : 1600)
        ui().switchMode('drive')
        await until(street)
        await watch('Daytime cruise', 3200)
        for (const [title, view, preset] of [
            ['Drive in rain', 'hood', 'Rain'],
            ['Night drive', 'chase', 'Night'],
            ['Drive in fog', 'hood', 'Fog'],
        ] as const) {
            await current().client.submit({ SetEnvironment: { environment: weather[preset] } })
            signal.throwIfAborted()
            changeView(view)
            await watch(title, 3650)
            await until(street)
        }

        // A separate, seeded run keeps the cruise intact. Evaluate the very same
        // plan and time window with the safety study engine, then replay actual frames.
        const index = plans.plans.findIndex((p) => p.events.some((e) => e.id === 'walk-cross'))
        if (index < 0) return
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
        await current().client.submit({ SetEnvironment: { environment: sunshine } })
        signal.throwIfAborted()
        const trial = await api.createSession({
            project_id: harbor,
            plan_index: index,
            mode: 'realtime',
            dt,
        })
        signal.throwIfAborted()
        show({ title: 'Pedestrian crossing' })
        join(trial, city)
        await until(() => connected() && frameBuffer.latest()!.tick >= steps && street())
        show({ title: 'Half-speed replay', result })
        const peak = (result.critical_tick ?? 40) * dt
        // From above the crossing, the gap between the bumper and pedestrian is visible.
        const start = trial.snapshot.entities.find((e) => e.id === trial.ego_entity_id)
        const pedestrian = frameBuffer
            .latest()
            ?.snapshot.entities.find((e) => e.id === result.other_id)
        if (start && pedestrian) {
            const x = start.pose.position.x
            const { y, z } = pedestrian.pose.position
            lookAt({ x: x - 11, y: y - 13, z: z + 19 }, { x, y: y - 9, z })
        }
        recorder.replayWindow(Math.max(0, peak - 0.45), peak + 2.05)
        await until(() => !recorder.inClip())
        ui().join(original, harbor)
    }
}
