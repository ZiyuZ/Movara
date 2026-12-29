import type { Draft } from '@/events/EventEditor'
import { usePlacement } from '@/events/placement'
import { useWalk } from './useWalk'
import { useEffect, useLayoutEffect, useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import type {
    LaneKey,
    ScenarioEvent,
    TrafficVersion,
    TrafficPlansState,
    TrafficPlanSet,
    TrafficPlan,
    PlannedFlow,
} from '@/generated'
import * as api from '@/api/http'
import { markEdited } from '@/store/exports'
import { useUI } from '@/store/uiStore'
import { editFeedback } from '@/store/notices'
import { navigate } from '@/store/camera'

type Edit = (set: TrafficPlanSet, version: TrafficPlansState['version']) => TrafficPlanSet
export function flowKey(f: PlannedFlow) {
    const key = (k: LaneKey) => [k.road_id, k.section_index, k.lane_id, !!k.opposite]
    return JSON.stringify([key(f.entry), key(f.exit), f.policy])
}
export function useTraffic(id = '', editing: boolean, revision?: number, loadGuides = false) {
    const cache = useQueryClient()
    const enabled = !!id && editing
    const key = ['traffic', id, revision]
    const query = useQuery({
        queryKey: key,
        queryFn: () => api.getTrafficPlans(id),
        enabled: enabled || (!!id && loadGuides),
        refetchOnWindowFocus: false,
    })
    const state = query.data
    const set = state?.plans
    const active = set?.active ?? 0
    const plan = set?.plans[active]
    const junction = useUI((s) => s.junctionId)
    const [index, select] = useState<number>()
    const [draft, stage] = useState<PlannedFlow>()
    const walk = useWalk(id)
    const [event, editEvent] = useState<Draft & { version: TrafficVersion }>()
    const eventDirty = event?.event !== event?.original
    const dirty = enabled && (!!draft || eventDirty || walk.dirty)
    // The map handles selections outside the React workbench tree.
    useLayoutEffect(() => {
        useUI.setState({ trafficDraft: dirty })
    }, [dirty])
    function openEvent(event: ScenarioEvent, create = false) {
        if (!state) return
        inspect()
        editEvent({ event, original: create ? undefined : event, version: state.version })
    }
    const reset = () => {
        editEvent(undefined)
        walk.reset()
        select(undefined)
        stage(undefined)
    }
    useEffect(reset, [id, editing, active, revision])
    useEffect(() => {
        if (junction != null) reset()
    }, [junction])
    function inspect(i?: number) {
        useUI.setState({ junctionId: undefined, selected: 'project', inspector: true })
        editEvent(undefined)
        walk.reset()
        select(i)
        stage(undefined)
    }
    // Apply queued edits to the latest confirmed plan, including a previous field's blur.
    const mutation = useMutation({
        scope: { id: 'plan-' + id },
        mutationFn: async (edit: Edit | boolean) => {
            await cache.cancelQueries({ queryKey: key, exact: true })
            const latest = cache.getQueryData<TrafficPlansState>(key)
            if (!latest) throw new Error('No project selected')
            return typeof edit === 'boolean'
                ? api.moveTrafficHistory(id, { redo: edit, version: latest.version })
                : api.putTrafficPlans(id, {
                      plans: edit(latest.plans, latest.version),
                      version: latest.version,
                  })
        },
        onSuccess: async (result, edit) => {
            markEdited(id)
            editFeedback('traffic', id)
            // A tab remount may have started a second read while the write was pending.
            await cache.cancelQueries({ queryKey: key, exact: true })
            cache.setQueryData(key, result)
            if (
                typeof edit === 'boolean' &&
                useUI.getState().projectId === id &&
                useUI.getState().mode === 'traffic'
            )
                inspect()
        },
        onError(error) {
            editFeedback('traffic', id, error)
            if (error instanceof api.VersionConflict) {
                reset()
                void cache.invalidateQueries({ queryKey: ['projects'] })
                void cache.invalidateQueries({ queryKey: key })
            }
        },
    })
    const save = mutation.mutate
    function update(
        edit: (p: TrafficPlan) => TrafficPlan,
        done?: () => void,
        expected?: TrafficPlansState['version'],
    ) {
        save(
            (s, version) => {
                if (expected && !api.sameTrafficVersion(expected, version))
                    throw new api.VersionConflict('Reopen to load changes')
                return { ...s, plans: s.plans.map((p, i) => (i === active ? edit(p) : p)) }
            },
            { onSuccess: done },
        )
    }
    const flow =
        enabled && junction == null
            ? (draft ?? (index == null ? undefined : plan?.flows[index]))
            : undefined
    const showRoute = !!flow
    useEffect(() => {
        if (showRoute) navigate('fit')
    }, [showRoute])
    const preview = useQuery({
        queryKey: [
            'preview',
            id,
            revision,
            flow?.entry,
            flow?.exit,
            flow?.stops,
            flow?.model,
            flow?.policy,
        ],
        enabled: !!flow,
        staleTime: Infinity,
        queryFn: () => {
            if (!flow) throw new Error('Missing flow')
            return api.previewRoute(id, {
                entry: flow.entry,
                exit: flow.exit,
                stops: flow.stops,
                model: flow.model,
                policy: flow.policy,
            })
        },
    })
    useEffect(() => {
        if (!enabled || mutation.isPending) return
        function onKey(e: KeyboardEvent) {
            if (e.defaultPrevented || e.isComposing || useUI.getState().palette) return
            const blocked =
                'input,textarea,select,[contenteditable],[role=combobox][aria-expanded=true],[role=dialog],[role=alertdialog],[role=menu],[role=listbox]'
            const inControl =
                (e.target instanceof Element && e.target.closest(blocked)) ||
                document.activeElement?.closest(blocked)
            if (e.key === 'Escape' && !inControl) {
                if (usePlacement.getState().picking) return
                if (dirty) {
                    e.preventDefault()
                    inspect(draft && index != null ? index : undefined)
                    return
                }
                if (junction != null || index != null || walk.edit || event) {
                    e.preventDefault()
                    inspect()
                }
                return
            }
            if (dirty || !(e.ctrlKey || e.metaKey) || e.key.toLowerCase() !== 'z' || inControl)
                return
            e.preventDefault()
            if (e.shiftKey ? state?.can_redo : state?.can_undo) save(e.shiftKey)
        }
        window.addEventListener('keydown', onKey)
        return () => window.removeEventListener('keydown', onKey)
    }, [enabled, save, state, dirty, draft, index, junction, walk.edit, event, mutation.isPending])
    return {
        state,
        walk,
        event,
        dirty,
        eventDirty,
        openEvent,
        editEvent,
        plan,
        update,
        save,
        inspect,
        index,
        flow,
        stage,
        draft,
        preview,
        junction,
        error: query.error,
        pending: mutation.isPending,
    }
}
