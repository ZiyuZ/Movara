import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Plus, X } from 'lucide-react'
import { NumberInput } from '@/components/ui/number-input'
import { Button } from '@/components/ui/button'
import { Choice } from '@/traffic/Fields'
import type { LayoutEdit, RoadSummary, LaneProfile } from '@/generated'
import type { RoadEditor } from './useRoad'
import { laneName } from './LanePins'

type Point = [number, number]

function Stations({
    points,
    width,
    length,
    apply,
    disabled,
    initial,
    reserved,
}: {
    points: Point[]
    width: boolean
    length: number
    apply: (values: Point[]) => void
    disabled: boolean
    initial: number
    reserved?: Point[]
}) {
    const { t } = useTranslation()
    const title = t(width ? 'Lane width' : 'Speed limit')
    const unit = width ? 'm' : 'km/h'
    const end = Math.floor((length - (width ? 0 : 0.1)) * 10) / 10
    const gap = points.reduce(
        (best, [s], i) => {
            const next = points[i + 1]?.[0] ?? end
            return next - s > best.span ? { span: next - s, index: i } : best
        },
        { span: 0, index: -1 },
    )
    function add(station?: number) {
        if (disabled) return
        if (!points.length) return apply([[0, initial]])
        const at = Math.round((station ?? points[gap.index][0] + gap.span / 2) * 10) / 10
        if (at < 0 || at > end || points.some(([s]) => Math.abs(s - at) < 0.1)) return
        const i = points.findLastIndex(([s]) => s < at)
        const [prev, v] = points[Math.max(0, i)]
        const next = points[i + 1]
        const f = next && i >= 0 ? (at - prev) / (next[0] - prev) : 0
        const value = width && next ? v + (next[1] - v) * f * f * (3 - 2 * f) : v
        const result = points.slice()
        result.splice(i + 1, 0, [at, Number(value.toFixed(3))])
        apply(result)
    }
    function update(i: number, k: 0 | 1, n: number) {
        const result = points.slice()
        const [s, v] = points[i]
        result[i] = k === 0 ? [n, v] : [s, n]
        apply(result)
    }
    const top = Math.max(4, ...points.map(([, v]) => v))
    const x = (s: number) => (s / length) * 220
    const y = (v: number) => 32 - (v / top) * 28
    const curve = points
        .map(([s, v], i) => {
            if (!i) return 'M' + x(s) + ' ' + y(v)
            const [p, w] = points[i - 1],
                d = x(s - p) / 3
            return width
                ? 'C' + [x(p) + d, y(w), x(s) - d, y(v), x(s), y(v)].join(' ')
                : 'H' + x(s) + 'V' + y(v)
        })
        .join(' ')
    return (
        <fieldset disabled={disabled}>
            <div className="lane-stations text-muted-foreground">
                <span>{t('Station')} · m</span>
                <span>
                    {title} · {unit}
                </span>
                <Button
                    variant="ghost"
                    size="icon-xs"
                    aria-label={t('Add station') + ' · ' + title}
                    disabled={points.length > 0 && gap.span < 0.3}
                    onClick={() => add()}
                >
                    <Plus />
                </Button>
            </div>
            {points.length > 0 ? (
                <svg
                    className="w-full text-primary cursor-crosshair"
                    onClick={(ev) => {
                        const svg = ev.currentTarget,
                            matrix = svg.getScreenCTM()
                        if (matrix)
                            add(
                                (new DOMPoint(ev.clientX, ev.clientY).matrixTransform(
                                    matrix.inverse(),
                                ).x *
                                    length) /
                                    220,
                            )
                    }}
                    viewBox="-3 0 226 34"
                    role="img"
                    aria-label={title}
                >
                    <title>{t('Plot hint')}</title>
                    {reserved?.map(([start, end]) => (
                        <rect
                            key={start}
                            x={x(start)}
                            y={0}
                            width={x(end - start)}
                            height={32}
                            fill="#d78c25"
                            opacity=".25"
                        />
                    ))}
                    <path
                        d={curve + 'H220V32H' + x(points[0][0]) + 'Z'}
                        fill="currentColor"
                        fillOpacity=".10"
                    />
                    <path d={curve + 'H220'} fill="none" stroke="currentColor" strokeWidth="1.2" />
                    {points.map(([s, v]) => (
                        <circle key={s} cx={x(s)} cy={y(v)} r="2" fill="currentColor" />
                    ))}
                </svg>
            ) : (
                <p className="field-note">{t('Road speed applies')}</p>
            )}
            {points.map(([s, v], i) => (
                <div key={s} className="lane-stations">
                    <NumberInput
                        label={title + ' · ' + t('Station') + ' ' + (i + 1)}
                        value={s}
                        step={0.1}
                        disabled={width && i === 0}
                        min={i ? points[i - 1][0] + 0.1 : 0}
                        max={points[i + 1] ? points[i + 1][0] - 0.1 : end}
                        set={(n) => update(i, 0, n)}
                    />
                    <NumberInput
                        label={title + ' ' + (i + 1)}
                        value={Number(v.toFixed(width ? 2 : 1))}
                        step={width ? 0.05 : 1}
                        min={1}
                        max={width ? 12 : 180}
                        set={(n) => update(i, 1, n)}
                    />
                    <Button
                        variant="ghost"
                        size="icon-xs"
                        aria-label={t('Remove station') + ' ' + (i + 1) + ' · ' + title}
                        disabled={width && i === 0}
                        onClick={() => apply(points.filter((_, k) => k !== i))}
                    >
                        <X />
                    </Button>
                </div>
            ))}
        </fieldset>
    )
}

export function LaneProfiles({ road, editor }: { road: RoadSummary; editor: RoadEditor }) {
    const { t } = useTranslation()
    const [selected, set] = useState<number>()
    const profile = road.lane_profiles.find((l) => l.lane === selected) ?? road.lane_profiles[0]
    if (!profile) return null
    return (
        <details>
            <summary>{t('Lane profiles')}</summary>
            <Choice
                label={t('Lane')}
                choices={road.lanes.map(String)}
                value={String(profile.lane)}
                display={(s) => laneName(Number(s))}
                set={(s) => set(Number(s))}
            />
            <ProfileDraft
                key={profile.lane + ':' + editor.state?.revision}
                road={road}
                profile={profile}
                editor={editor}
            />
        </details>
    )
}

function reservedSpans(road: RoadSummary) {
    const gaps: Point[] = []
    let at = 0
    for (const [start, end] of road.width_spans.toSorted(([a], [b]) => a - b)) {
        if (start > at + 0.001) gaps.push([at, start])
        at = Math.max(at, end)
    }
    if (at && at < road.length - 0.001) gaps.push([at, road.length])
    return gaps
}

function ProfileDraft({
    road,
    profile,
    editor,
}: {
    road: RoadSummary
    profile: LaneProfile
    editor: RoadEditor
}) {
    const { t } = useTranslation()
    const [widths, setWidths] = useState<Point[]>()
    const [speeds, setSpeeds] = useState<Point[]>()
    const { lane } = profile
    const [targets, choose] = useState<number[]>([])
    const reserved = reservedSpans(road)
    const blocked = widths?.some(([s, v], i) => {
        const next = widths[i + 1]
        return next && v !== next[1] && reserved.some(([a, b]) => s < b && next[0] > a)
    })
    function save() {
        const edits: LayoutEdit[] = []
        for (const lane of [profile.lane, ...targets]) {
            if (widths) edits.push({ kind: 'lane_widths', road: road.id, lane, points: widths })
            if (speeds)
                edits.push({
                    kind: 'lane_speeds',
                    road: road.id,
                    lane,
                    section: 0,
                    speeds: speeds.map(([s_offset, kph]) => ({ s_offset, mps: kph / 3.6 })),
                })
        }
        editor.submit(edits)
    }
    return (
        <>
            <p className="field-note">
                {t('Station help')} · {road.length.toFixed(1)} m
            </p>
            <Stations
                width
                length={road.length}
                disabled={editor.pending}
                points={widths ?? profile.widths}
                reserved={reserved}
                initial={road.width}
                apply={setWidths}
            />
            {blocked && <p className="field-note text-amber-600">{t('Width overlap')}</p>}
            <Stations
                width={false}
                length={road.length}
                disabled={editor.pending}
                points={speeds ?? profile.speeds.map((s) => [s.s_offset, s.mps * 3.6])}
                initial={Math.round((road.speed_mps ?? 13.89) * 3.6)}
                apply={setSpeeds}
            />
            {(widths || speeds) && road.lane_profiles.length > 1 && (
                <>
                    <p className="field-note">{t('Copy edited profiles')}</p>
                    <div className="flex flex-wrap gap-1">
                        {road.lane_profiles
                            .filter((p) => p.lane !== lane)
                            .map(({ lane: l }) => (
                                <Button
                                    size="xs"
                                    variant={targets.includes(l) ? 'secondary' : 'outline'}
                                    key={l}
                                    aria-pressed={targets.includes(l)}
                                    onClick={() =>
                                        choose(
                                            targets.includes(l)
                                                ? targets.filter((v) => v !== l)
                                                : [...targets, l],
                                        )
                                    }
                                >
                                    {laneName(l)}
                                </Button>
                            ))}
                    </div>
                </>
            )}
            {(widths || speeds) && (
                <div className="flex gap-1 my-2 justify-end">
                    <Button
                        size="xs"
                        variant="ghost"
                        disabled={editor.pending}
                        onClick={() => {
                            setWidths(undefined)
                            setSpeeds(undefined)
                            choose([])
                        }}
                    >
                        {t('Cancel')}
                    </Button>
                    <Button size="xs" disabled={editor.pending || blocked} onClick={save}>
                        {t('Apply')}
                    </Button>
                </div>
            )}
        </>
    )
}
