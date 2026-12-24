import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Vector3 } from 'three'
import { Button } from '@/components/ui/button'
import { Choice, Numeric } from '@/traffic/Fields'
import { navigate } from '@/store/camera'
import type { RoadTangent, RoadSummary, LayoutEdit } from '@/generated'
import type { RoadEditor } from './useRoad'
import { DragHandle } from './DragHandle'

type Props = { road: RoadSummary; editor: RoadEditor }
type XY = [number, number]
const degrees = 180 / Math.PI
const closed = (r: RoadSummary) => r.controls[0].every((v, i) => v === r.controls.at(-1)![i])
function path(r: RoadSummary) {
    return {
        kind: 'road_path' as const,
        id: r.id,
        points: r.controls.slice(),
        radii: r.radii.slice(),
        tangents: r.tangents.slice(),
    }
}
function reshape(r: RoadSummary, i: number, t: RoadTangent | null, radius: number | null = null) {
    const edit = path(r)
    edit.tangents = r.controls.map((_, j) => (i === j ? t : (r.tangents[j] ?? null)))
    const first = closed(r) ? 0 : 1
    edit.radii = r.controls
        .slice(first, -1)
        .map((_, j) => (j === i - first ? radius : (r.radii[j] ?? null)))
    return edit
}
function auto(r: RoadSummary, i: number): RoadTangent {
    const p = r.controls,
        [x, y] = p[i],
        a = p[i - 1] ?? p[i],
        b = p[i + 1] ?? p[i]
    const near = Math.hypot(x - a[0], y - a[1]) || 1
    const far = Math.hypot(x - b[0], y - b[1]) || 1
    const angle = Math.atan2(
        (y - a[1]) / near + (b[1] - y) / far,
        (x - a[0]) / near + (b[0] - x) / far,
    )
    return [angle, near / 3, far / 3]
}
function adjust(t: RoadTangent, i: number, h: number, d: number): RoadTangent {
    const [angle, a, b] = t
    const lengths: XY = i ? [a, d] : [d, b]
    if (t.length === 3) return [h, ...lengths]
    return [angle, ...lengths, i ? t[3] : h, i ? h : t[4]]
}
export function Tangents({
    editor,
    road: r,
    origin,
    index,
}: {
    editor: RoadEditor
    road: RoadSummary
    origin: Vector3
    index: number
}) {
    const { t } = useTranslation()
    const [draft, set] = useState<RoadTangent>()
    const tangent = draft ?? r.tangents[index]
    if (!tangent || editor.pending) return null
    return [0, 1].map((i) => {
        if (!(i ? r.controls[index + 1] : r.controls[index - 1])) return null
        const angle = tangent.length === 3 ? tangent[0] : i ? tangent[4] : tangent[3]
        const point = origin
            .clone()
            .addScaledVector(
                new Vector3(Math.cos(angle), 0, -Math.sin(angle)),
                i ? tangent[2] : -tangent[1],
            )
        const shifted = (v: Vector3) => {
            const p = v
                .clone()
                .sub(origin)
                .multiplyScalar(i ? 1 : -1)
            return adjust(
                tangent,
                i,
                Math.atan2(-p.z, p.x),
                Math.max(0.1, Math.round(p.length() * 10) / 10),
            )
        }
        return (
            <DragHandle
                key={i}
                origin={origin}
                point={point}
                label={t(i ? 'Outgoing tangent' : 'Incoming tangent')}
                preview={(v) => set(v && shifted(v))}
                commit={(v) => editor.submit([reshape(r, index, shifted(v))])}
            />
        )
    })
}
export function Alignment({ road: r, editor }: Props) {
    const { t } = useTranslation()
    const p = r.controls
    const i = editor.anchor ?? 0
    const n = p.length - 1
    const [merge, setMerge] = useState('')
    if (r.imported || r.roundabout || n < 1) return null
    const loop = closed(r)
    const editable = r.axis === 'Path' || (r.axis === 'Line' && n === 1)
    const tangent = r.tangents[i]
    const radius = r.radii[i - (loop ? 0 : 1)]
    const middle = i > 0 && i < n
    const point = p[i]
    function submit(edit: LayoutEdit) {
        editor.submit([edit])
    }
    function change(v: RoadTangent | null) {
        submit(reshape(r, i, v))
    }
    const others =
        editor.state?.roads.filter(
            (s) =>
                s.id !== r.id &&
                !s.roundabout &&
                !s.imported &&
                [s.path[0], s.path.at(-1)!].some((a) =>
                    [r.path[0], r.path.at(-1)!].some(
                        (b) => Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z) < 0.01,
                    ),
                ),
        ) ?? []
    const other = others.find((s) => s.id === merge) ?? others[0]
    const join =
        other && !loop && !middle && point && editable
            ? [0, other.path.length - 1].find(
                  (j) => Math.hypot(other.path[j].x - point[0], other.path[j].y - point[1]) < 0.01,
              )
            : undefined
    function align() {
        if (!other || join === undefined) return
        const a = other.path[join],
            b = other.path[join === 0 ? 1 : join - 1]
        const sign = i === 0 ? -1 : 1
        const heading = Math.atan2(sign * (b.y - a.y), sign * (b.x - a.x))
        const [, incoming, outgoing] = tangent ?? auto(r, i)
        change([heading, incoming, outgoing])
    }
    return (
        <details
            open={editor.anchor !== undefined && !!point}
            onToggle={(e) => {
                if (e.currentTarget.open && editor.anchor === undefined) editor.setAnchor(0)
                else if (!e.currentTarget.open && point) editor.setAnchor(undefined)
            }}
        >
            <summary>
                {t('Plan alignment')} · {p.length}
            </summary>
            <fieldset disabled={editor.pending}>
                <div className="flex gap-1 flex-wrap my-1">
                    {p.map((q, j) => (
                        <Button
                            key={j}
                            size="xs"
                            variant={j === i ? 'secondary' : 'outline'}
                            onClick={() => {
                                editor.setAnchor(j)
                                navigate(
                                    'focus',
                                    {
                                        x: q[0],
                                        y: q[1],
                                        z: r.path[Math.round((j / n) * (r.path.length - 1))].z,
                                    },
                                    65,
                                )
                            }}
                        >
                            P{j + 1}
                        </Button>
                    ))}
                </div>
                {point && editable && (
                    <>
                        {point.map((v, k) => (
                            <Numeric
                                key={k}
                                label={k ? 'Y' : 'X'}
                                unit="m"
                                step={0.01}
                                min={-1e6}
                                max={1e6}
                                value={v}
                                set={(x) => {
                                    const next = path(r)
                                    const q: XY = k ? [point[0], x] : [x, point[1]]
                                    next.points[i] = q
                                    if (loop && !middle) next.points[0] = next.points[n] = q
                                    submit(next)
                                }}
                            />
                        ))}
                        {(!loop || middle) && (
                            <Choice
                                label={t('Point shape')}
                                value={
                                    tangent
                                        ? tangent.length === 3
                                            ? 'Smooth tangent'
                                            : 'Free tangents'
                                        : radius
                                          ? 'Corner radius'
                                          : 'Automatic'
                                }
                                choices={[
                                    'Automatic',
                                    'Smooth tangent',
                                    ...(middle ? ['Free tangents', 'Corner radius'] : []),
                                ]}
                                display={(k) => t(k)}
                                set={(mode) => {
                                    const [h, a, b] = tangent ?? auto(r, i)
                                    if (mode === 'Automatic') change(null)
                                    else if (mode === 'Corner radius')
                                        submit(reshape(r, i, null, 25))
                                    else
                                        change(
                                            mode === 'Smooth tangent' ? [h, a, b] : [h, a, b, h, h],
                                        )
                                }}
                            />
                        )}
                        {tangent && (
                            <>
                                {tangent.length === 3 && (
                                    <Numeric
                                        label={t('Bearing angle')}
                                        min={-180}
                                        max={180}
                                        step={0.1}
                                        value={tangent[0] * degrees}
                                        unit="°"
                                        set={(h) => change([h / degrees, tangent[1], tangent[2]])}
                                    />
                                )}
                                {[0, 1].map((k) => {
                                    if (k ? i === n : i === 0) return null
                                    const h =
                                        tangent.length === 3
                                            ? tangent[0]
                                            : k
                                              ? tangent[4]
                                              : tangent[3]
                                    const len = k ? tangent[2] : tangent[1]
                                    return (
                                        <div key={k}>
                                            {tangent.length === 5 && (
                                                <Numeric
                                                    label={t(k ? 'Exit angle' : 'Entry angle')}
                                                    min={-180}
                                                    max={180}
                                                    step={0.1}
                                                    unit="°"
                                                    value={h * degrees}
                                                    set={(v) =>
                                                        change(adjust(tangent, k, v / degrees, len))
                                                    }
                                                />
                                            )}
                                            <Numeric
                                                label={t(
                                                    k ? 'Outgoing tangent' : 'Incoming tangent',
                                                )}
                                                min={0.05}
                                                max={5000}
                                                step={0.05}
                                                unit="m"
                                                value={len}
                                                set={(v) => change(adjust(tangent, k, h, v))}
                                            />
                                        </div>
                                    )
                                })}
                                <p className="field-note">{t('Tangent help')}</p>
                            </>
                        )}
                        {radius != null && middle && (
                            <Numeric
                                label={t('Corner radius')}
                                min={6}
                                max={5000}
                                value={radius}
                                unit="m"
                                step={0.1}
                                set={(v) => submit(reshape(r, i, null, v))}
                            />
                        )}
                        <div className="flex gap-1 flex-wrap my-1">
                            <Button
                                size="xs"
                                variant="outline"
                                onClick={() => editor.setTool('insert')}
                            >
                                {t('Insert point')}
                            </Button>
                            <Button
                                size="xs"
                                variant="outline"
                                disabled={!middle || (loop && n <= 3)}
                                onClick={() => {
                                    const edit = path(r)
                                    edit.points.splice(i, 1)
                                    edit.tangents.splice(i, 1)
                                    edit.radii.splice(loop ? i : i - 1, 1)
                                    submit(edit)
                                    editor.setAnchor(i - 1)
                                }}
                            >
                                {t('Remove point')}
                            </Button>
                        </div>
                    </>
                )}
                {!editable && (
                    <Button
                        size="xs"
                        variant="outline"
                        onClick={() => submit({ kind: 'explicit_path', id: r.id })}
                    >
                        {t('Convert to tangents')}
                    </Button>
                )}
                {other && (
                    <>
                        <Choice
                            label={t('Joined road')}
                            value={other.id}
                            choices={others.map((s) => s.id)}
                            set={setMerge}
                            display={(k) => 'R' + k}
                        />
                        {join !== undefined && (
                            <Button size="xs" variant="outline" onClick={align}>
                                {t('Align tangent')}
                            </Button>
                        )}
                        <Button
                            size="xs"
                            variant="outline"
                            onClick={() =>
                                submit({ kind: 'merge_roads', id: r.id, other: other.id })
                            }
                        >
                            {t('Merge roads')}
                        </Button>
                    </>
                )}
            </fieldset>
        </details>
    )
}
