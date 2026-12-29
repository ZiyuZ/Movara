import { Transition } from './Transition'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { create } from 'zustand'
import { persist } from 'zustand/middleware'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Switch } from '@/components/ui/switch'
import { Numeric, Choice } from '@/traffic/Fields'
import type { LayoutEdit, RoadSummary } from '@/generated'
import type { RoadEditor } from './useRoad'

export type Section = Pick<
    RoadSummary,
    | 'left'
    | 'right'
    | 'walk_widths'
    | 'cycleways'
    | 'median_guardrail'
    | 'bike_guardrail'
    | 'crossing'
> & {
    name: string
    automatic?: [boolean, boolean]
    widths: number[]
    center?: Pick<RoadSummary['markings'][number], 'pattern' | 'color' | 'width'>
}
function section(
    name: string,
    n: number,
    width: number,
    walk: number,
    bike: number | null,
    median = false,
    oneWay = false,
): Section {
    return {
        name,
        left: oneWay ? 0 : n,
        right: n,
        widths: Array(n * (oneWay ? 1 : 2)).fill(width),
        walk_widths: [walk, walk],
        cycleways: [oneWay ? null : bike, bike],
        median_guardrail: median,
        bike_guardrail: !!bike && median,
        crossing: walk > 0,
        center: oneWay
            ? undefined
            : { pattern: n >= 2 ? 'solid solid' : 'solid', width: 0.15, color: 'yellow' },
    }
}
const presets = [
    { ...section('Local street', 1, 3, 2, 1.8), automatic: [true, true] },
    section('Collector', 2, 3.25, 2.5, 1.8),
    section('Urban arterial', 3, 3.5, 3, 2.2, true),
    {
        ...section('One-way street', 2, 3.25, 2, 1.8, false, true),
        cycleways: [0.75, 1.8],
        automatic: [true, true],
    },
    { ...section('Rural road', 1, 3.5, 0, 0.85), automatic: [true, true] },
] satisfies Section[]
const useSections = create<{ items: Section[] }>()(
    persist<{ items: Section[] }>(() => ({ items: [] }), { name: 'movara.road-sections' }),
)
function lanes(s: Pick<Section, 'left' | 'right'>) {
    return [
        ...Array.from({ length: s.left }, (_, i) => i + 1),
        ...Array.from({ length: s.right }, (_, i) => -i - 1),
    ]
}
function capture(r: RoadSummary, name: string): Section {
    const { left, right, walk_widths, cycleways, median_guardrail, bike_guardrail, crossing } = r
    const widths = lanes(r).map(
        (id) => r.lane_profiles.find((p) => p.lane === id)?.widths[0]?.[1] ?? r.width,
    )
    const c = r.markings.find((m) => !m.lane)
    return {
        name,
        left,
        right,
        walk_widths,
        cycleways,
        automatic: [r.automatic_shoulders?.[0] != null, r.automatic_shoulders?.[1] != null],
        median_guardrail,
        bike_guardrail,
        crossing,
        widths,
        center: c && { pattern: c.pattern, color: c.color, width: c.width },
    }
}
export function sectionEdits(s: Section, id: string): LayoutEdit[] {
    const [l, r] = s.walk_widths
    const edits: LayoutEdit[] = [
        { kind: 'road_lanes', id, forward: s.right, reverse: s.left },
        { kind: 'road_walks', id, left: l > 0, right: r > 0 },
        {
            kind: 'road_cycleways',
            id,
            left: s.cycleways[0],
            right: s.cycleways[1],
            // Older saved sections predate the automatic flags. A narrow
            // strip cannot be a dedicated bike lane.
            automatic: s.automatic ?? [
                (s.cycleways[0] ?? 1) < 1,
                (s.cycleways[1] ?? 1) < 1,
            ],
            median_guardrail: s.median_guardrail,
            bike_guardrail: s.bike_guardrail,
        },
        { kind: 'road_crossing', id, crossing: s.crossing },
    ]
    if (l || r) edits.push({ kind: 'road_sidewalks', id, left: l || 2, right: r || 2 })
    lanes(s).forEach((lane, i) =>
        edits.push({ kind: 'lane_widths', road: id, lane, points: [[0, s.widths[i]]] }),
    )
    if (s.center) edits.push({ kind: 'road_marking', lane: 0, road: id, ...s.center })
    return edits
}
function Diagram({ s }: { s: Section }) {
    const colors = ['#9dabb5', '#438784', '#475962', '#778490']
    const edge = (i: number) => {
        const width = s.cycleways[i]
        const safety = s.automatic?.[i] && (!(i ? s.right : s.left) || (width ?? 0) < 1)
        return strip(width, safety ? 3 : 1, '', -2 - i)
    }
    const strip = (width: number | null, k: number, symbol: string, i: number) =>
        width ? (
            <span key={i} style={{ flex: width, background: colors[k] }} title={width + ' m'}>
                {symbol}
            </span>
        ) : null
    return (
        <div className="section-diagram">
            {strip(s.walk_widths[0], 0, '', -1)}
            {edge(0)}
            {lanes(s).map((lane, i) => strip(s.widths[i], 2, lane > 0 ? '↓' : '↑', i))}
            {edge(1)}
            {strip(s.walk_widths[1], 0, '', -4)}
        </div>
    )
}
export function DrawTemplate({ editor }: { editor: RoadEditor }) {
    const { t } = useTranslation()
    const items = useSections((s) => s.items)
    const list = [...presets, ...items]
    const o = editor.options
    return (
        <Choice
            label={t('Template')}
            value={o.template?.name ?? '–'}
            choices={['–', ...list.map((s) => s.name)]}
            display={(k) =>
                k === '–' ? t('Custom section') : presets.some((s) => s.name === k) ? t(k) : k
            }
            set={(key) => {
                const template = list.find((s) => s.name === key)
                editor.configure(
                    template
                        ? {
                              ...o,
                              template,
                              left: template.left,
                              right: template.right,
                              crossing: template.crossing,
                          }
                        : { ...o, template: undefined },
                )
            }}
        />
    )
}
export function Templates({ editor, road }: { editor: RoadEditor; road: RoadSummary }) {
    const { t } = useTranslation()
    const saved = useSections((s) => s.items)
    const [chosen, choose] = useState('0'),
        [name, rename] = useState(''),
        [ids, select] = useState<string[]>([])
    const list = [...presets, ...saved],
        index = list[Number(chosen)] ? Number(chosen) : 0,
        s = list[index]
    const candidates =
        editor.state?.roads.filter((r) => !r.read_only && !r.imported && !r.roundabout) ?? []
    const targets = candidates.filter((r) => r.id === road.id || ids.includes(r.id))
    const valid =
        name.trim() && name.trim() !== '–' && !list.some((item) => item.name === name.trim())
    return (
        <details>
            <summary>{t('Section templates')}</summary>
            <fieldset disabled={editor.pending}>
                <Choice
                    label={t('Template')}
                    value={String(index)}
                    choices={list.map((_, i) => String(i))}
                    display={(i) =>
                        Number(i) < presets.length ? t(list[Number(i)].name) : list[Number(i)].name
                    }
                    set={choose}
                />
                <Diagram s={s} />
                <Transition key={road.id} road={road} editor={editor} section={s} />
                <p className="field-note">
                    {s.left} + {s.right} · {Array.from(new Set(s.widths)).join(' / ')} m ·{' '}
                    {t('Sidewalks')} {s.walk_widths.join(' / ')} m · {t('Paved edges')}{' '}
                    {s.cycleways.map((w) => w ?? 0).join(' / ')} m
                </p>
                {candidates.length > 1 && (
                    <>
                        <div className="flex items-center justify-between">
                            <Button
                                size="xs"
                                variant="ghost"
                                onClick={() =>
                                    select(
                                        targets.length === candidates.length
                                            ? []
                                            : candidates.map((r) => r.id),
                                    )
                                }
                            >
                                {t(
                                    targets.length === candidates.length
                                        ? 'Only this road'
                                        : 'Select all roads',
                                )}
                            </Button>
                            <span className="font-mono">
                                {targets.length}/{candidates.length}
                            </span>
                        </div>
                        <div className="road-targets">
                            {candidates.map((r) => (
                                <Button
                                    key={r.id}
                                    size="xs"
                                    variant="outline"
                                    title={r.name}
                                    disabled={r.id === road.id}
                                    aria-pressed={r.id === road.id || ids.includes(r.id)}
                                    onClick={() =>
                                        select(
                                            ids.includes(r.id)
                                                ? ids.filter((v) => v !== r.id)
                                                : [...ids, r.id],
                                        )
                                    }
                                >
                                    R{r.id}
                                </Button>
                            ))}
                        </div>
                    </>
                )}
                <p className="field-note">{t('Section help')}</p>
                <Button
                    className="w-full"
                    size="xs"
                    onClick={() => editor.submit(targets.flatMap((r) => sectionEdits(s, r.id)))}
                >
                    {t('Apply section')} · {targets.length}
                </Button>
                <div className="library-row flex gap-1">
                    <Input
                        aria-label={t('Template name')}
                        className="h-6 min-w-0"
                        placeholder={t('Template name')}
                        maxLength={36}
                        value={name}
                        onChange={(e) => rename(e.target.value)}
                    />
                    <Button
                        size="xs"
                        variant="outline"
                        disabled={!valid}
                        onClick={() => {
                            useSections.setState({ items: [...saved, capture(road, name.trim())] })
                            choose(String(list.length))
                            rename('')
                        }}
                    >
                        {t('Save section')}
                    </Button>
                </div>
                {index >= presets.length && (
                    <Button
                        variant="ghost"
                        size="xs"
                        onClick={() => {
                            if (editor.options.template?.name === s.name)
                                editor.configure({ ...editor.options, template: undefined })
                            useSections.setState({ items: saved.filter((v) => v !== s) })
                            choose('0')
                        }}
                    >
                        {t('Delete template')}
                    </Button>
                )}
            </fieldset>
        </details>
    )
}
export function Ramp({ editor }: { editor: RoadEditor }) {
    const { t } = useTranslation(),
        o = editor.options
    return (
        <details>
            <summary>{t('Ramp connection')}</summary>
            <label>
                {t('Entrance ramp')}
                <Switch
                    aria-label={t('Entrance ramp')}
                    checked={o.merge}
                    onCheckedChange={(merge) => editor.configure({ ...o, merge })}
                />
            </label>
            <Numeric
                label={t('Radius')}
                value={o.rampRadius}
                min={80}
                max={500}
                unit="m"
                set={(rampRadius) => editor.configure({ ...o, rampRadius })}
            />
            <Numeric
                label={t('Sweep angle')}
                value={o.rampAngle}
                min={6}
                max={89}
                unit="°"
                set={(rampAngle) => editor.configure({ ...o, rampAngle })}
            />
            <Button size="xs" variant="outline" onClick={() => editor.setTool('ramp')}>
                {t(o.merge ? 'Place entrance' : 'Place exit')}
            </Button>
        </details>
    )
}
