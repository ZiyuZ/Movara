import { Connections, changeCurve } from './Connections'
import { Switch } from '@/components/ui/switch'
import { manualEdit, laneName } from './LanePins'
import { navigate } from '@/store/camera'
import { useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@/components/ui/button'
import { Choice, Numeric } from '@/traffic/Fields'
import { useSignalPreview } from '@/traffic/signalPreview'
import type { JunctionSummary, RoadSummary, TurnOption } from '@/generated'
import type { RoadEditor } from './useRoad'

export function Markings({ road, editor }: { road: RoadSummary; editor: RoadEditor }) {
    const { t } = useTranslation()
    const [draft, set] = useState(road.markings[0])
    if (!draft) return null
    const { lane, start, end, pattern, color, width } = draft
    const tooShort = end < start + 0.05
    const stations = road.markings.filter((m) => m.lane === lane)
    const lines = [...new Set(road.markings.map((m) => String(m.lane)))]
    return (
        <fieldset disabled={editor.pending}>
            <Choice
                label={t('Boundary')}
                choices={lines}
                value={String(lane)}
                display={(key) => (key === '0' ? t('Centerline') : laneName(Number(key)))}
                set={(key) => set(road.markings.find((m) => m.lane === Number(key))!)}
            />
            <div className="flex gap-1 flex-wrap my-1">
                {stations.map((m) => (
                    <Button
                        size="xs"
                        key={m.start}
                        variant={start === m.start && end === m.end ? 'secondary' : 'outline'}
                        onClick={() => set(m)}
                    >
                        {+m.start.toFixed(2)}–{+m.end.toFixed(2)} m · {t(m.pattern)}
                    </Button>
                ))}
            </div>
            <Numeric
                label={t('Start station')}
                value={start}
                max={road.length}
                step={0.1}
                unit="m"
                set={(start) => set({ ...draft, start })}
            />
            <Numeric
                label={t('End station')}
                value={end}
                max={road.length}
                step={0.1}
                unit="m"
                set={(end) => set({ ...draft, end })}
            />
            <Choice
                label={t('Line pattern')}
                choices={[
                    'solid',
                    'broken',
                    'solid solid',
                    'broken broken',
                    'solid broken',
                    'broken solid',
                ]}
                display={(v) => t(v)}
                value={pattern}
                set={(pattern) => set({ ...draft, pattern })}
            />
            <Choice
                label={t('Paint color')}
                choices={['white', 'yellow']}
                display={(v) => t(v)}
                value={color}
                set={(color) => set({ ...draft, color })}
            />
            <Numeric
                label={t('Line width')}
                min={0.05}
                max={0.5}
                step={0.01}
                unit="m"
                value={width}
                set={(width) => set({ ...draft, width })}
            />
            <div className="flex gap-1 my-1">
                <Button
                    variant="outline"
                    size="xs"
                    onClick={() => set({ ...draft, start: 0, end: road.length })}
                >
                    {t('Entire length')}
                </Button>
                <Button
                    size="xs"
                    disabled={tooShort}
                    onClick={() =>
                        editor.submit([{ kind: 'road_marking_range', road: road.id, ...draft }])
                    }
                >
                    {t('Apply marking')}
                </Button>
            </div>
            {tooShort && <p role="alert">{t('Marking length required')}</p>}
            <p className="field-note">{t('Marking help')}</p>
        </fieldset>
    )
}

function approach(m: TurnOption, j: JunctionSummary) {
    if (m.approach) return m.approach
    const p = m.path[0]
    if (!p) return ''
    const x = p.x - j.center.x,
        y = p.y - j.center.y
    return Math.abs(x) > Math.abs(y) ? (x > 0 ? 'East' : 'West') : y > 0 ? 'North' : 'South'
}
function highlight(turn?: TurnOption) {
    useSignalPreview.setState({ highlight: turn })
}
export function TurnEditor({ j, editor }: { j: JunctionSummary; editor: RoadEditor }) {
    const { t } = useTranslation()
    useEffect(() => () => highlight(), [j])
    if (!j.movements.length && !j.contacts.length) return null
    const grouped: Record<string, TurnOption[]> = {}
    for (const m of j.movements) {
        const key = [m.from, m.visit, m.lane].join(':')
        const lane = (grouped[key] ??= [])
        lane.push(m)
    }
    function toggle(m: TurnOption) {
        if (m.manual) {
            const reset = changeCurve(j, m)
            return editor.submit(
                reset.curves.length === j.curves.length
                    ? [manualEdit(j, m)]
                    : [reset, manualEdit(j, m)],
            )
        }
        const prohibited = j.movements
            .filter((v) => (v.id === m.id ? v.allowed : !v.allowed))
            .map((v) => v.id)
        editor.submit([{ kind: 'junction_turns', id: j.id, prohibited }])
    }
    return (
        <>
            <div className="flex items-center justify-between">
                <h4>{t('Lane movements')}</h4>
                {!!j.contacts.length && !j.read_only && (
                    <Button
                        size="xs"
                        variant={editor.linkStart === undefined ? 'outline' : 'secondary'}
                        disabled={editor.pending}
                        onClick={() => {
                            if (editor.linkStart !== undefined)
                                return editor.setLinkStart(undefined)
                            editor.setTool('select')
                            editor.setCurve(undefined)
                            editor.setLinkStart(null)
                            navigate('focus')
                        }}
                    >
                        {t(editor.linkStart === undefined ? 'Connect lanes' : 'Cancel')}
                    </Button>
                )}
            </div>
            {editor.linkStart !== undefined && (
                <p className="field-note text-primary">
                    {editor.linkStart
                        ? editor.linkStart.road +
                          '/' +
                          laneName(editor.linkStart.lane) +
                          ' → ' +
                          t('Pick outlet')
                        : t('Pick inlet')}
                </p>
            )}
            <Connections j={j} editor={editor} />
            <p className="field-note">{t('Turn help')}</p>
            <fieldset disabled={editor.pending || j.read_only}>
                {Object.entries(grouped).map(([key, list]) => {
                    const m = list[0]
                    return (
                        <div key={key} className="flex flex-wrap items-center gap-1 py-0.5">
                            <span className="mr-auto font-mono text-xs">
                                {t(approach(m, j))} · {m.from}/{laneName(m.lane)}
                            </span>
                            {list.map((turn) => (
                                <Button
                                    key={JSON.stringify([
                                        turn.id,
                                        turn.to,
                                        turn.target_visit,
                                        turn.target,
                                    ])}
                                    size="xs"
                                    variant={turn.allowed ? 'secondary' : 'outline'}
                                    title={
                                        (turn.allowed && !turn.permitted
                                            ? t('Restricted by signs') + ' · '
                                            : '') +
                                        (turn.manual ? t('Remove connection') + ' ' : '') +
                                        '→ ' +
                                        turn.to +
                                        '/' +
                                        laneName(turn.target)
                                    }
                                    aria-pressed={turn.allowed}
                                    className={
                                        turn.allowed
                                            ? turn.permitted
                                                ? ''
                                                : 'text-amber-600 line-through'
                                            : 'text-destructive line-through'
                                    }
                                    onFocus={() => highlight(turn)}
                                    onBlur={() => highlight()}
                                    onMouseEnter={() => highlight(turn)}
                                    onMouseLeave={() => highlight()}
                                    onClick={() => toggle(turn)}
                                >
                                    {turn.manual
                                        ? '→ ' + turn.to + '/' + laneName(turn.target) + ' ×'
                                        : t('Turn ' + turn.id.split(':').at(-1))}
                                </Button>
                            ))}
                        </div>
                    )
                })}
            </fieldset>
        </>
    )
}

export function JunctionLayout({ j, editor }: { j: JunctionSummary; editor: RoadEditor }) {
    const { t } = useTranslation()
    const [scope, choose] = useState('all')
    if (!j.geometry || j.read_only) return null
    const arms = new Map<string, TurnOption>()
    for (const m of j.movements) arms.set(JSON.stringify([m.from, m.visit, Math.sign(m.lane)]), m)
    const arm = arms.get(scope)
    const road = editor.state?.roads.find((r) => r.id === arm?.from)
    const prev =
        arm &&
        j.layouts.find(
            (a) => a.road === arm.from && a.visit === arm.visit && a.side === Math.sign(arm.lane),
        )
    const geometry = prev?.geometry ?? j.geometry
    const plantingLabel = geometry.island_radius != null ? t('Right-turn islands') : t('Corner planting')
    const crossing = prev ? prev.crossing : (road?.crossing_width ?? null)
    function apply(value: typeof geometry | null, width = crossing) {
        if (!arm) {
            const edit = { kind: 'junction_geometry', id: j.id, geometry: value } as const
            // Persist implicit signal control with the island in one undoable edit.
            return editor.submit(
                value?.island_radius && !j.control
                    ? [{ kind: 'junction_control', id: j.id, control: 'signals' }, edit]
                    : [edit],
            )
        }
        const approaches = j.layouts.filter((a) => a !== prev)
        if (value)
            approaches.push({
                road: arm.from,
                visit: arm.visit,
                side: Math.sign(arm.lane),
                geometry: value,
                crossing: width,
            })
        editor.submit([{ kind: 'junction_approaches', id: j.id, approaches }])
    }
    const fields = [
        ['clearance', 'Junction clearance', 2, 60],
        ['crossing_offset', 'Crosswalk setback', 0, 20],
        ['stop_gap', 'Stop line gap', 0.5, 20],
    ] as const
    return (
        <details>
            <summary>{t('Junction geometry')}</summary>
            <fieldset disabled={editor.pending}>
                <Choice
                    label={t('Geometry scope')}
                    value={arm ? scope : 'all'}
                    choices={['all', ...arms.keys()]}
                    set={(key) => {
                        choose(key)
                        const target = arms.get(key)?.path[0]
                        navigate('focus', target ?? j.center, target ? 38 : 60)
                    }}
                    display={(key) => {
                        const m = arms.get(key)
                        if (!m) return t('Junction defaults')
                        return (
                            t(approach(m, j)) +
                            ' · R' +
                            m.from +
                            (m.visit ? ' #' + (m.visit + 1) : '') +
                            (j.layouts.some(
                                (a) =>
                                    a.road === m.from &&
                                    a.side === Math.sign(m.lane) &&
                                    a.visit === m.visit,
                            )
                                ? ' •'
                                : '')
                        )
                    }}
                />
                {!arm && (
                    <>
                        {j.signalized && j.approaches.length === 2 && (
                            <label>
                                <span>{t('Central island')}</span>
                                <Switch
                                    size="sm"
                                    checked={geometry.island_radius != null}
                                    onCheckedChange={(on) =>
                                        apply({
                                            ...geometry,
                                            island_radius: on ? Math.min(4, geometry.clearance / 2) : undefined,
                                        })
                                    }
                                />
                            </label>
                        )}
                        {geometry.island_radius != null && (
                            <Numeric
                                label={t('Central island radius')}
                                value={geometry.island_radius}
                                min={1}
                                max={30}
                                step={0.1}
                                unit="m"
                                set={(v) => apply({ ...geometry, island_radius: v })}
                            />
                        )}
                        <label>
                            <span>{plantingLabel}</span>
                            <Switch
                                size="sm"
                                checked={geometry.corner_plantings ?? false}
                                onCheckedChange={(on) =>
                                    apply({ ...geometry, corner_plantings: on || undefined })
                                }
                            />
                        </label>
                        {j.space && (
                            <div className="field-note tabular-nums">
                                {t('Sidewalk overlap')} · {j.space.sidewalk_overlap_m2.toFixed(2)} m²
                                {j.space.island_clearance_m != null && (
                                    <div>
                                        {t('Island clearance')} · {j.space.island_clearance_m.toFixed(2)} m
                                    </div>
                                )}
                                {geometry.corner_plantings && (
                                    <div>{plantingLabel} · {j.space.planting_count}</div>
                                )}
                            </div>
                        )}
                    </>
                )}
                {arm && road && !road.roundabout && (
                    <>
                        {j.geometry.island_radius != null && (
                            <label>
                                <span>{t('Through guide')}</span>
                                <Switch
                                    size="sm"
                                    checked={geometry.through_guide ?? j.geometry.through_guide ?? true}
                                    onCheckedChange={(on) => apply({ ...geometry, through_guide: on })}
                                />
                            </label>
                        )}
                        {geometry.left_wait_m != null && (
                            <Numeric
                                label={t('Left-turn waiting area')}
                                value={geometry.left_wait_m}
                                min={8}
                                max={25}
                                step={0.5}
                                unit="m"
                                set={(left_wait_m) => apply({ ...geometry, left_wait_m })}
                            />
                        )}
                        <label>
                            <span>{t('Approach crossing')}</span>
                            <Switch
                                size="sm"
                                checked={crossing !== null}
                                disabled={!crossing && !road.sidewalks.every(Boolean)}
                                onCheckedChange={(on) => apply(geometry, on ? 3 : null)}
                            />
                        </label>
                        {crossing !== null && (
                            <Numeric
                                label={t('Crosswalk width')}
                                value={crossing}
                                min={0.5}
                                max={12}
                                step={0.1}
                                unit="m"
                                set={(v) => apply(geometry, v)}
                            />
                        )}
                    </>
                )}
                {fields.map(([key, label, min, max]) => (
                    <Numeric
                        key={key}
                        min={min}
                        max={max}
                        unit="m"
                        step={0.1}
                        label={t(label)}
                        value={geometry[key]}
                        set={(v) => apply({ ...geometry, [key]: v })}
                    />
                ))}
                <p className="field-note">{t('Setback help')}</p>
                <Button
                    variant="outline"
                    size="xs"
                    disabled={!!arm && !prev}
                    onClick={() => apply(null)}
                >
                    {t(arm ? 'Use junction defaults' : 'Reset geometry')}
                </Button>
            </fieldset>
        </details>
    )
}

export function ApproachSigns({ j, editor }: { j: JunctionSummary; editor: RoadEditor }) {
    const { t } = useTranslation()
    const signs =
        j.control && typeof j.control === 'object' && 'approaches' in j.control
            ? j.control.approaches.signs
            : undefined
    if (!signs) return null
    const arms = new Map<string, TurnOption>()
    for (const m of j.movements) arms.set([m.from, m.visit, Math.sign(m.lane)].join(':'), m)
    return (
        <>
            {Array.from(arms, ([key, m]) => {
                const road = m.from,
                    visit = m.visit,
                    side = Math.sign(m.lane)
                const prev = signs.find(
                    (s) => s.road === road && s.visit === visit && s.side === side,
                )
                const label = t(approach(m, j)) + ' · ' + 'R' + road + '/' + (side > 0 ? 'L' : 'R')
                return (
                    <Choice
                        key={key}
                        label={label}
                        value={prev?.sign ?? 'none'}
                        choices={['none', 'stop', 'yield'] as const}
                        display={(v) =>
                            t(v === 'none' ? 'No sign' : v === 'stop' ? 'Stop sign' : 'Yield')
                        }
                        set={(sign) => {
                            const next = signs.filter((s) => s !== prev)
                            if (sign !== 'none') next.push({ road, visit, side, sign })
                            editor.submit([
                                {
                                    kind: 'junction_control',
                                    id: j.id,
                                    control: { approaches: { signs: next } },
                                },
                            ])
                        }}
                    />
                )
            })}
        </>
    )
}
