import { reveal } from '@/lib/reveal'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useEffect, useState, useRef } from 'react'
import { markEdited } from '@/store/exports'
import { useUI } from '@/store/uiStore'
import { navigate, selectJunction, useCamera } from '@/store/camera'
import type {
    LaneContact,
    BoardFace,
    PavementKind,
    ProjectInfo,
    LayoutEdit,
    RoadSummary,
} from '@/generated'
import * as api from '@/api/http'
import { i18n } from '@/i18n'
import { editFeedback, editHint } from '@/store/notices'

import type { Section } from './Templates'
import type { Reference } from './reference'
export type RoadTool =
    | 'select'
    | 'draw'
    | 'ring'
    | 'split'
    | 'taper'
    | 'prepend'
    | 'extend'
    | 'insert'
    | 'crosswalk'
    | 'board'
    | 'stencil'
    | 'highway'
    | 'ramp'
export function roadShortcut(e: KeyboardEvent) {
    if (e.defaultPrevented || e.isComposing || useUI.getState().palette) return false
    const selector =
        'input,textarea,select,[contenteditable],[role=combobox][aria-expanded=true],[role=dialog],[role=alertdialog],[role=menu],[role=listbox]'
    return (
        !(e.target instanceof Element && e.target.closest(selector)) &&
        !document.activeElement?.closest(selector)
    )
}
function joinsEndpoint(edit: LayoutEdit, roads: RoadSummary[]) {
    if (edit.kind !== 'draw_road') return false
    return roads.some(({ path }) =>
        [path[0], path.at(-1)].some(
            (point) =>
                point &&
                [edit.start, edit.end].some(
                    ([x, y]) => Math.hypot(point.x - x, point.y - y) < 0.01,
                ),
        ),
    )
}

export function useRoad(project: ProjectInfo | undefined, active: boolean) {
    const cache = useQueryClient()
    const id = project?.project_id
    const query = useQuery({
        queryKey: ['road', id, project?.revision],
        queryFn: () => api.roadState(id!),
        enabled: !!id && active,
        staleTime: Infinity,
        gcTime: 30_000,
    })
    const state = query.data
    const [tool, setTool] = useState<RoadTool>('select')
    const drawOnEntry = useRef(false)
    function startDrawing() {
        drawOnEntry.current = true
        useUI.getState().switchMode('road')
    }
    const [reference, setReference] = useState<Reference>()
    useEffect(() => setReference(undefined), [id])
    const [curve, setCurve] = useState<string>()
    const [anchor, setAnchor] = useState<number>()
    const [linkStart, setLinkStart] = useState<LaneContact | null>()
    const [profileOpen, showProfile] = useState(false)
    const [selected, select] = useState<string>()
    const [options, configure] = useState({
        left: 1,
        right: 1,
        crossing: true,
        crossWidth: 3,
        template: undefined as Section | undefined,
        boardSide: -1,
        face: 'speed_limit' as BoardFace | 'speed_limit' | 'end_speed_limit',
        paintLane: -1,
        paintLength: 3,
        paintText: '40',
        paintKind: 'arrow_through' as PavementKind,
        median: 5,
        shoulder: 2,
        highwayLanes: 3,
        highwayWidth: 3.5,
        rampRadius: 160,
        rampAngle: 38,
        merge: false,
        kph: 40,
        curve: false,
        to: 2,
        side: -1,
        radius: 24,
        arms: 4,
        lanes: 1,
    })
    const junctionId = useUI((s) => s.junctionId)
    const junction = state?.junctions.find((j) => j.index === junctionId)
    const road = junction ? undefined : state?.roads.find((r) => r.id === selected)
    function pick(r?: RoadSummary, focus = false) {
        select(r?.id)
        useUI.setState({ selected: 'project', junctionId: undefined, inspector: true })
        if (focus && r)
            navigate('focus', r.path[Math.floor(r.path.length / 2)], Math.max(36, r.length * 1.2))
    }
    function junctionAt(index: number, focus = false) {
        select(undefined)
        selectJunction(index)
        if (focus) navigate('focus')
    }
    useEffect(() => {
        select(undefined)
        showProfile(false)
        setTool(drawOnEntry.current && project?.editable ? 'draw' : 'select')
        drawOnEntry.current = false
    }, [active, id, project?.editable])
    useEffect(() => {
        if (junctionId !== undefined) select(undefined)
    }, [junctionId])
    useEffect(() => {
        setCurve(undefined)
        setAnchor(undefined)
    }, [active, id, junctionId, selected, tool])
    useEffect(() => setLinkStart(undefined), [id, active, junctionId, state?.revision])
    useEffect(() => {
        if (tool !== 'select') setLinkStart(undefined)
    }, [tool])
    const locked = useRef(false)
    const mutation = useMutation({
        mutationFn: async (action: LayoutEdit[] | boolean) => {
            if (!state || !id) throw Error('No project selected')
            const revision = state.revision
            return typeof action === 'boolean'
                ? api.roadHistory(id, { redo: action, revision })
                : api.editRoads(id, { edits: action, preview: false, revision })
        },
        onSuccess: async ({ info, state: next }, action) => {
            const id = info.project_id
            markEdited(id)
            editFeedback('road', id)
            await cache.cancelQueries({ queryKey: ['projects'] })
            cache.setQueryData(['road', id, next.revision], next)
            await cache.fetchQuery({
                queryKey: ['network', id, next.revision],
                queryFn: () => api.getNetworkView(info.project_id),
                staleTime: Infinity,
            })
            const publish = () => {
                cache.setQueryData<ProjectInfo[]>(['projects'], (list) =>
                    list?.map((p) => (p.project_id === id && p.revision <= info.revision ? info : p)),
                )
            }
            // Never animate a drag commit or small inspector adjustments.
            const history = typeof action === 'boolean'
            const structural = history || next.roads.length !== state?.roads.length ||
                action.some((e) => e.kind === 'road_lanes' || e.kind === 'road_cycleways')
            const ui = useUI.getState()
            if (structural && ui.projectId === id && ui.mode === 'road') {
                const directional = !history && useCamera.getState().view === 'ortho'
                await reveal(publish, directional ? action : undefined)
            } else publish()
            void cache.invalidateQueries({ queryKey: ['traffic', id] })
            if (useUI.getState().projectId !== id || useUI.getState().mode !== 'road') return
            if (
                state &&
                typeof action !== 'boolean' &&
                next.junctions.length === state.junctions.length &&
                action.some((edit) => joinsEndpoint(edit, state.roads))
            )
                editHint(i18n.t('Endpoint joined'))
            const added = next.roads.find((r) => !state?.roads.some((old) => old.id === r.id))
            if (typeof action !== 'boolean' && added) pick(added)
            else if (road && !next.roads.some((r) => r.id === road.id)) pick()
            if (junction && !next.junctions.some((j) => j.id === junction.id)) pick()
            if (
                tool === 'board' ||
                tool === 'ramp' ||
                tool === 'stencil' ||
                tool === 'highway' ||
                tool === 'insert' ||
                tool === 'crosswalk' ||
                tool === 'split' ||
                tool === 'taper' ||
                tool === 'ring' ||
                tool === 'prepend' ||
                tool === 'extend'
            )
                setTool('select')
        },
        onError(e) {
            editFeedback('road', id, e)
            void cache.invalidateQueries({ queryKey: ['projects'] })
        },
        onSettled() {
            locked.current = false
        },
    })
    function submit(action: LayoutEdit[] | boolean) {
        if (locked.current || !state?.editable) return
        locked.current = true
        mutation.mutate(action)
    }
    function remove() {
        if (road && !road.read_only) submit([{ kind: 'delete_selection', ids: [road.id] }])
    }
    useEffect(() => {
        if (!active || !state?.editable) return
        function key(e: KeyboardEvent) {
            if (!roadShortcut(e) || e.altKey) return
            if (e.ctrlKey || e.metaKey) {
                if (e.key.toLowerCase() === 'z') {
                    e.preventDefault()
                    if (e.shiftKey ? state?.can_redo : state?.can_undo) submit(e.shiftKey)
                }
                return
            }
            if (e.repeat) return
            if (e.key === 'Escape') {
                setLinkStart(undefined)
                setCurve(undefined)
                setAnchor(undefined)
            }
            if (e.key.toLowerCase() === 'r') setTool('draw')
            if (e.key.toLowerCase() === 'v') setTool('select')
            if (e.key === 'Delete' || e.key === 'Backspace') {
                e.preventDefault()
                if (tool === 'select') remove()
            }
        }
        window.addEventListener('keydown', key)
        return () => window.removeEventListener('keydown', key)
    })
    return {
        startDrawing,
        reference,
        setReference,
        state,
        error: query.error,
        tool,
        setTool,
        options,
        curve,
        setCurve,
        anchor,
        setAnchor,
        linkStart,
        setLinkStart,
        profileOpen,
        showProfile,
        configure,
        pick,
        junctionAt,
        road,
        junction,
        submit,
        remove,
        pending: mutation.isPending,
    }
}
export type RoadEditor = ReturnType<typeof useRoad>
