import { maxDrivingLanes } from './useRoad'
import { OutlineFilter, PanelTitle, Section } from '@/shell/PanelTools'
import { ReferencePanel } from './ReferenceLayer'
import { Stencils } from './Stencils'
import { Templates, Ramp } from './Templates'
import { SpeedBoards } from './SpeedBoards'
import { Alignment } from './Alignment'
import { Walkways } from './Walkways'
import { LaneProfiles } from './LaneProfiles'
import { ProfileChart, fixedKnot } from './ProfileChart'
import { Maximize2 } from 'lucide-react'
import { Markings, TurnEditor, ApproachSigns, JunctionLayout } from './Boundaries'
import { useUI } from '@/store/uiStore'
import { selectJunction } from '@/store/camera'
import { useQuery } from '@tanstack/react-query'
import { reviewTapers } from '@/api/http'
import { navigate } from '@/store/camera'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Route, Waypoints, Scissors, Trash2, TriangleAlert, LocateFixed, Plus } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Switch } from '@/components/ui/switch'
import type { WorkspaceData } from '@/shell/useWorkspace'
import { Choice, Numeric } from '@/traffic/Fields'
import { diagnostic } from '@/i18n'
import type { JunctionSummary, ProfileGuide, RoadSummary } from '@/generated'
import type { RoadEditor } from './useRoad'
type Props = { data: WorkspaceData }
function TaperChecks({ data }: Props) {
    const { t } = useTranslation()
    const id = data.active!.project_id,
        revision = data.road.state!.revision
    const [enabled, enable] = useState(false)
    const [speed, setSpeed] = useState(40)
    const query = useQuery({
        queryKey: ['tapers', id, revision, speed],
        queryFn: () => reviewTapers(id, revision, speed),
        enabled,
        staleTime: Infinity,
    })
    return (
        <div className="traffic-fields road-fields px-2">
            <label>
                {t('Review tapers')}
                <Switch size="sm" checked={enabled} onCheckedChange={enable} />
            </label>
            {enabled && (
                <>
                    <small className="text-muted-foreground">DB 4201/T 702-2024 C.2.8.2</small>
                    <Numeric
                        label={t('Design speed')}
                        value={speed}
                        min={1}
                        max={300}
                        unit="km/h"
                        set={setSpeed}
                    />
                    {query.error && <p>{diagnostic(query.error)}</p>}
                    {query.data?.length === 0 && <small>{t('No lane transitions')}</small>}
                    {query.data?.map(({ lane, station_span_m, minimum_m, shortfall_m, tip }, i) => (
                        <Button
                            key={i}
                            className="tree issue"
                            size="xs"
                            variant="ghost"
                            onClick={() => {
                                const road = data.road.state?.roads.find(
                                    (r) => r.id === lane.road_id,
                                )
                                if (!road) return
                                data.road.setTool('select')
                                data.road.pick(road)
                                navigate(
                                    'focus',
                                    road.path[
                                        Math.round((tip / road.length) * (road.path.length - 1))
                                    ],
                                    Math.max(45, 2 * station_span_m),
                                )
                            }}
                        >
                            {!!shortfall_m && <TriangleAlert className="text-amber-500" />}R
                            {lane.road_id}/{lane.lane_id} · {station_span_m.toFixed(1)} m ·{' '}
                            {minimum_m === null
                                ? t('No minimum')
                                : t('Minimum') + ' ' + minimum_m + ' m'}
                        </Button>
                    ))}
                </>
            )}
        </div>
    )
}
export function RoadOutline({ data }: Props) {
    const { t } = useTranslation()
    const { state, road, junction, pick, junctionAt, error, setTool } = data.road
    const [text, search] = useState('')
    const match = (name: string) => name.toLowerCase().includes(text.toLowerCase().trim())
    const roads = state?.roads.filter((r) => match('R' + r.id + ' ' + r.name)) ?? []
    const junctions = state?.junctions.filter((j) => match(j.id + ' ' + t('Junction'))) ?? []
    return (
        <aside>
            <PanelTitle panel="outline" title={t('Outline')}>
                {state && <code>r{state.revision}</code>}
            </PanelTitle>
            <OutlineFilter label={t('Search roads and junctions')} value={text} onChange={search} />
            {error && <p className="px-3 py-2 text-destructive">{diagnostic(error)}</p>}
            {state && (
                <div className="plans flex-1 overflow-auto">
                    <ReferencePanel key={data.active?.project_id} editor={data.road} />
                    {text && !roads.length && !junctions.length && (
                        <p className="px-3 py-2">{t('No matches')}</p>
                    )}
                    <Section label={t('Roads')} count={roads.length}>
                        {roads.map((r) => (
                            <Button
                                className="tree"
                                variant="ghost"
                                size="xs"
                                key={r.id}
                                aria-pressed={r.id === road?.id}
                                onClick={(ev) => {
                                    setTool('select')
                                    pick(r, ev.detail === 0 || ev.detail === 2)
                                }}
                            >
                                <Route />
                                <span className="truncate">
                                    R{r.id} · {r.name}
                                </span>
                                <code>
                                    {r.left}+{r.right}
                                </code>
                            </Button>
                        ))}
                        {!state.roads.length && state.editable && (
                            <Button
                                size="xs"
                                className="ml-2"
                                variant="ghost"
                                onClick={() => setTool('draw')}
                            >
                                <Plus />
                                {t('First road')}
                            </Button>
                        )}
                    </Section>
                    <Section label={t('Junctions')} count={junctions.length}>
                        {junctions.map((j) => (
                            <Button
                                key={j.id}
                                className="tree"
                                variant="ghost"
                                size="xs"
                                aria-pressed={j.id === junction?.id}
                                onClick={(ev) => {
                                    setTool('select')
                                    junctionAt(j.index, ev.detail === 0 || ev.detail === 2)
                                }}
                            >
                                <Waypoints />
                                <span className="truncate">
                                    {t('Junction')} {j.id.replace(/^auto:/, '')}
                                </span>
                            </Button>
                        ))}
                    </Section>
                    <Section label={t('Review')} count={state.warnings.length}>
                        {state.warnings.map((w, i) => {
                            const r = state.roads.find((r) => r.id === w.road),
                                j = state.junctions.find((j) => j.id === w.junction)
                            return (
                                <Button
                                    key={i}
                                    className="tree issue"
                                    size="xs"
                                    variant="ghost"
                                    onClick={() => {
                                        setTool('select')
                                        if (j) junctionAt(j.index, true)
                                        else if (r) pick(r, true)
                                        else navigate('fit')
                                    }}
                                >
                                    <TriangleAlert />
                                    {r ? 'R' + r.id + ' · ' : ''}
                                    {t(w.message)}
                                </Button>
                            )
                        })}
                        {state.editable && !!state.roads.length && <TaperChecks data={data} />}
                    </Section>
                </div>
            )}
        </aside>
    )
}
function Profile({
    road: r,
    guide: g,
    editor,
}: {
    road: RoadSummary
    guide: ProfileGuide
    editor: RoadEditor
}) {
    const { t } = useTranslation()
    const points = g.points
    function apply(points: ProfileGuide['points']) {
        editor.submit([{ kind: 'road_profile', id: r.id, points }])
    }
    function update(i: number, k: 1 | 2, v: number) {
        const next = structuredClone(points)
        next[i][k] = v
        apply(next)
    }
    const level = (s: number) => g.levels.some(([a, b]) => a - 1e-5 <= s && s <= b + 1e-5)
    // A new knot must preserve both the value and derivative of the existing Hermite segment.
    let span = 0,
        at = 0
    for (let i = 1; i < points.length; i++) {
        const start = points[i - 1][0],
            end = points[i][0]
        if (end - start > span && !level((start + end) / 2)) {
            span = end - start
            at = i
        }
    }
    function insert() {
        const [s, z, g0] = points[at - 1],
            [, end, g1] = points[at]
        const next = points.slice()
        next.splice(at, 0, [
            s + span / 2,
            (z + end) / 2 + (span * (g0 - g1)) / 800,
            (150 * (end - z)) / span - (g0 + g1) / 4,
        ])
        apply(next)
    }
    const heights = points.map(([, z]) => z)
    const minZ = Math.min(...heights)
    const maxZ = Math.max(...heights)
    const zSummary =
        Math.abs(maxZ - minZ) < 0.01
            ? `${minZ.toFixed(1)} m`
            : `${minZ.toFixed(1)}–${maxZ.toFixed(1)} m`
    return (
        <details>
            <summary>
                <span>{t('Elevation profile')}</span>
                <small className="ml-auto">{zSummary}</small>
            </summary>
            <div className="flex items-center justify-end gap-1 pb-1">
                <Button
                    size="xs"
                    variant="outline"
                    aria-pressed={editor.profileOpen}
                    aria-label={t('Expand profile')}
                    onClick={() => editor.showProfile(!editor.profileOpen)}
                >
                    <Maximize2 />
                    {t('Expand profile')}
                </Button>
                <Button
                    variant="outline"
                    size="icon-xs"
                    aria-label={t('Add elevation point')}
                    title={t('Add elevation point')}
                    disabled={span < 2e-6}
                    onClick={insert}
                >
                    <Plus />
                </Button>
            </div>
            <ProfileChart editor={editor} key={editor.state?.revision} />
            <div className="profile-row text-muted-foreground">
                <span>{t('Station')}</span>
                <span>{t('Height')}</span>
                <span>{t('Grade')}</span>
            </div>
            {points.map(([s, z, grade], i) => {
                const locked = fixedKnot(g, i)
                return (
                    <div className="profile-row" key={s}>
                        <small>{s.toFixed(1)} m</small>
                        {locked ? (
                            <small>{z.toFixed(2)} m</small>
                        ) : (
                            <Numeric
                                label={t('Height') + ' ' + (i + 1)}
                                unit="m"
                                value={+z.toFixed(2)}
                                min={-1000}
                                step={0.01}
                                set={(v) => update(i, 1, v)}
                            />
                        )}
                        {locked ? (
                            <small>{+grade.toFixed(2)} %</small>
                        ) : (
                            <Numeric
                                label={t('Grade') + ' ' + (i + 1)}
                                unit="%"
                                value={+grade.toFixed(2)}
                                min={-100}
                                max={100}
                                step={0.1}
                                set={(v) => update(i, 2, v)}
                            />
                        )}
                    </div>
                )
            })}
        </details>
    )
}
function RoadProperties({ editor, road: r }: { editor: RoadEditor; road: RoadSummary }) {
    const { t } = useTranslation()
    const { id } = r
    function cycleways(
        left = r.cycleways[0],
        right = r.cycleways[1],
        median = r.median_guardrail,
        bike = r.bike_guardrail,
    ) {
        editor.submit([
            {
                kind: 'road_cycleways',
                id,
                left,
                right,
                median_guardrail: median,
                bike_guardrail: bike && !!(left || right),
            },
        ])
    }
    const lanes = (forward: number, reverse: number) =>
        editor.submit([{ kind: 'road_lanes', id, forward, reverse }])
    const [side, choose] = useState<'left' | 'right'>('right')
    const [to, count] = useState(2)
    return (
        <>
            <h4>
                R{id} · {r.length.toFixed(1)} m{' '}
                <Button
                    className="ml-auto"
                    size="icon-xs"
                    variant="ghost"
                    aria-label={t('Focus selection')}
                    onClick={() => editor.pick(r, true)}
                >
                    <LocateFixed />
                </Button>
            </h4>
            <fieldset disabled={editor.pending || r.read_only}>
                <label>
                    {t('Name')}
                    <Input
                        key={r.name}
                        defaultValue={r.name}
                        onKeyDown={(e) => {
                            if (e.key === 'Enter') e.currentTarget.blur()
                            if (e.key === 'Escape') {
                                e.currentTarget.value = r.name
                                e.currentTarget.blur()
                            }
                        }}
                        onBlur={(e) => {
                            const name = e.target.value.trim()
                            e.target.value = r.name
                            if (name && name !== r.name)
                                editor.submit([{ kind: 'roads', id, set: { name, types: null } }])
                        }}
                    />
                </label>
                <h4>{t('Cross section')}</h4>
                <fieldset data-tour="section" disabled={r.imported}>
                    {!r.roundabout && (
                        <Numeric
                            label={t('Left lanes')}
                            max={maxDrivingLanes}
                            min={r.right ? 0 : 1}
                            value={r.left}
                            set={(n) => lanes(r.right, n)}
                        />
                    )}
                    <Numeric
                        label={t('Right lanes')}
                        min={r.left ? 0 : 1}
                        max={r.roundabout ? 256 : maxDrivingLanes}
                        value={r.right}
                        set={(n) => lanes(n, r.left)}
                    />
                    {!!r.lanes.length && (
                        <Numeric
                            label={t('Lane width')}
                            value={+r.width.toFixed(2)}
                            unit="m"
                            step={0.05}
                            min={1}
                            max={12}
                            set={(w) =>
                                editor.submit(
                                    r.lanes.map((lane) => ({
                                        kind: 'lane_widths',
                                        road: id,
                                        lane,
                                        points: [[0, w]],
                                    })),
                                )
                            }
                        />
                    )}
                    {!r.roundabout && (
                        <>
                            {r.cycleways.some((w, i) => !w && (i ? r.right : r.left)) && (
                                <Button
                                    variant="outline"
                                    size="xs"
                                    title={t('Automatic shoulder access')}
                                    onClick={() =>
                                        editor.submit([{ kind: 'auto_shoulders', id, width: 1.8 }])
                                    }
                                >
                                    {t('Auto shoulders')}
                                </Button>
                            )}
                            {r.cycleways.map((width, i) => {
                                const set = (w: number | null) =>
                                    i ? cycleways(undefined, w) : cycleways(w)
                                const access = r.automatic_shoulders?.[i]
                                const label = access == null
                                    ? t(i ? 'Right cycle lane' : 'Left cycle lane')
                                    : access
                                      ? t(i ? 'Right cycle shoulder' : 'Left cycle shoulder')
                                      : t(i ? 'Right safety shoulder' : 'Left safety shoulder')
                                return (
                                    <div key={label}>
                                        <label>
                                            {label}
                                            <Switch
                                                size="sm"
                                                checked={width !== null}
                                                onCheckedChange={(v) => set(v ? 2 : null)}
                                            />
                                        </label>
                                        {width !== null && (
                                            <Numeric
                                                label={access != null ? t('Shoulder') : t(
                                                    i
                                                        ? 'Right cycle lane width'
                                                        : 'Left cycle lane width',
                                                )}
                                                unit="m"
                                                step={0.1}
                                                value={width}
                                                min={access == null ? 1 : 0.1}
                                                max={4}
                                                set={set}
                                            />
                                        )}
                                    </div>
                                )
                            })}
                            <label>
                                {t('Median barrier')}
                                <Switch
                                    size="sm"
                                    disabled={!r.left || !r.right}
                                    checked={r.median_guardrail}
                                    onCheckedChange={(v) => cycleways(undefined, undefined, v)}
                                />
                            </label>
                            <label>
                                {t('Cycle lane barrier')}
                                <Switch
                                    size="sm"
                                    disabled={!r.cycleways.some((w, i) => w && r.automatic_shoulders?.[i] !== false)}
                                    checked={r.bike_guardrail}
                                    onCheckedChange={(v) =>
                                        cycleways(undefined, undefined, undefined, v)
                                    }
                                />
                            </label>
                            {r.sidewalks.map((v, i) => (
                                <label key={i}>
                                    {t(i ? 'Right sidewalk' : 'Left sidewalk')}
                                    <Switch
                                        size="sm"
                                        checked={v}
                                        onCheckedChange={(checked) =>
                                            editor.submit([
                                                {
                                                    kind: 'road_walks',
                                                    id,
                                                    left: i ? r.sidewalks[0] : checked,
                                                    right: i ? checked : r.sidewalks[1],
                                                },
                                            ])
                                        }
                                    />
                                </label>
                            ))}
                            <label>
                                {t('Crosswalks')}
                                <Switch
                                    size="sm"
                                    checked={r.crossing}
                                    onCheckedChange={(crossing) =>
                                        editor.submit([{ kind: 'road_crossing', id, crossing }])
                                    }
                                />
                            </label>
                        </>
                    )}
                </fieldset>
                {r.speed_mps !== null && (
                    <div className="property">
                        {t('Speed limit')}
                        <small>{Math.round(r.speed_mps * 3.6)} km/h</small>
                    </div>
                )}
                {!r.imported && !r.roundabout && (
                    <>
                        <h4>{t('Geometry and topology')}</h4>
                        <div className="flex flex-wrap gap-1 my-1">
                            <Button
                                size="xs"
                                variant="outline"
                                disabled={editor.pending}
                                onClick={() => editor.setTool('prepend')}
                            >
                                {t('Extend start')}
                            </Button>
                            <Button
                                size="xs"
                                variant="outline"
                                disabled={editor.pending}
                                onClick={() => editor.setTool('extend')}
                            >
                                {t('Extend end')}
                            </Button>
                            <Button
                                size="xs"
                                variant="outline"
                                disabled={editor.pending}
                                onClick={() => editor.setTool('split')}
                            >
                                <Scissors />
                                {t('Split road')}
                            </Button>
                        </div>
                    </>
                )}
                <Alignment editor={editor} road={r} />
                {r.profile && <Profile guide={r.profile} road={r} editor={editor} />}
                {r.ramp_available && <Ramp editor={editor} />}
                {!r.imported && !r.roundabout && (
                    <>
                        <Templates editor={editor} road={r} />
                        <Walkways editor={editor} road={r} />
                        <LaneProfiles key={r.id} editor={editor} road={r} />
                        <details>
                            <summary>{t('Lane markings')}</summary>
                            <Markings key={editor.state?.revision} road={r} editor={editor} />
                        </details>
                        <SpeedBoards editor={editor} road={r} />
                        <Stencils editor={editor} road={r} />
                        <details>
                            <summary>{t('Lane transition')}</summary>
                            <div className="flex gap-1">
                                {(['left', 'right'] as const).map((v) => (
                                    <Button
                                        variant="outline"
                                        size="xs"
                                        key={v}
                                        aria-pressed={side === v}
                                        onClick={() => choose(v)}
                                    >
                                        {t(v === 'left' ? 'Left' : 'Right')}
                                    </Button>
                                ))}
                            </div>
                            <Numeric
                                label={t('End lanes')}
                                value={to}
                                min={1}
                                max={maxDrivingLanes}
                                set={count}
                            />
                            <Button
                                size="xs"
                                variant="outline"
                                onClick={() => {
                                    editor.configure({
                                        ...editor.options,
                                        side: side === 'left' ? 1 : -1,
                                        to,
                                    })
                                    editor.setTool('taper')
                                }}
                            >
                                {t('Pick interval')}
                            </Button>
                        </details>
                    </>
                )}
                <div className="mt-4 border-t border-border pt-3">
                    <Button
                        size="xs"
                        className="w-full text-destructive hover:bg-destructive/10 hover:text-destructive"
                        variant="ghost"
                        onClick={editor.remove}
                    >
                        <Trash2 />
                        {t('Delete road')}
                    </Button>
                </div>
            </fieldset>
        </>
    )
}
function JunctionProperties({
    editor,
    junction: j,
}: {
    editor: RoadEditor
    junction: JunctionSummary
}) {
    const { t } = useTranslation()
    const options = [
        'auto',
        'uncontrolled',
        'signals',
        'all_stop',
        ...j.approaches.map((id) => 'yield:' + id),
    ]
    const labels: Record<string, string> = {
        auto: t('Automatic'),
        uncontrolled: t('Uncontrolled'),
        signals: t('Signals'),
        all_stop: t('All-way stop'),
        approaches: t('By approach'),
    }
    const value =
        typeof j.control === 'string'
            ? j.control
            : j.control && 'yield' in j.control
              ? 'yield:' + j.control.yield.road
              : j.control
                ? 'approaches'
                : 'auto'
    if (j.movements.length || value === 'approaches') options.push('approaches')
    return (
        <>
            <h4>
                {t('Junction')} {j.id.replace(/^auto:/, '')}
            </h4>
            <fieldset disabled={j.read_only || editor.pending}>
                <Choice
                    label={t('Control')}
                    choices={options}
                    value={value}
                    display={(v) => labels[v] ?? t('Yield') + ' · R' + v.slice(6)}
                    set={(v) => {
                        const control =
                            v === 'approaches'
                                ? { approaches: { signs: [] } }
                                : v === 'auto'
                                  ? null
                                  : v === 'signals' || v === 'uncontrolled' || v === 'all_stop'
                                    ? v
                                    : { yield: { road: v.slice(6) } }
                        editor.submit([{ kind: 'junction_control', id: j.id, control }])
                    }}
                />
                <ApproachSigns j={j} editor={editor} />
            </fieldset>
            <JunctionLayout j={j} editor={editor} />
            <div className="property">
                {t('Traffic lights')}
                <span>{t(j.signalized ? 'Enabled' : 'Disabled')}</span>
            </div>
            <div className="property">
                {t('Allowed turns')}
                <small>{j.turns}</small>
            </div>
            <div className="property">
                {t('Prohibited turns')}
                <small>{j.prohibited}</small>
            </div>
            {j.signalized && (
                <Button
                    size="xs"
                    className="w-full mt-1"
                    onClick={() => {
                        useUI.getState().switchMode('traffic')
                        selectJunction(j.index, 2)
                    }}
                >
                    {t('Edit signal cycle')}
                </Button>
            )}
            <TurnEditor j={j} editor={editor} />
            <h4>{t('Approaches')}</h4>
            {j.approaches.map((id) => (
                <Button
                    size="xs"
                    className="tree"
                    variant="ghost"
                    key={id}
                    onClick={() =>
                        editor.pick(
                            editor.state?.roads.find((r) => r.id === id),
                            true,
                        )
                    }
                >
                    <Route />R{id}
                </Button>
            ))}
        </>
    )
}
export function RoadInspector({ data }: Props) {
    const { t } = useTranslation()
    const editor = data.road
    const { road, junction, state } = editor
    return (
        <aside>
            <PanelTitle panel="inspector" title={t('Inspector')} />
            <div className="traffic-fields road-fields flex-1 overflow-auto">
                {junction ? (
                    <JunctionProperties junction={junction} editor={editor} />
                ) : road ? (
                    <RoadProperties key={road.id} road={road} editor={editor} />
                ) : (
                    <>
                        <h4>{data.active?.name}</h4>
                        <div className="property">
                            {t('Roads')}
                            <small>{state?.roads.length}</small>
                        </div>
                        <div className="property">
                            {t('Junctions')}
                            <small>{state?.junctions.length}</small>
                        </div>
                        <div className="property">
                            {t('Driving lanes')}
                            <small>{data.active?.driving_lanes}</small>
                        </div>
                        <div className="property">
                            {t('Crosswalks')}
                            <small>{data.network.data?.crosswalks.length}</small>
                        </div>
                    </>
                )}
            </div>
        </aside>
    )
}
