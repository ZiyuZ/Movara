import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { CubicBezierCurve3, Vector3 } from 'three'
import { toThree } from '@/lib/coords'
import { Button } from '@/components/ui/button'
import type { JunctionSummary, MovementCurve, TurnOption } from '@/generated'
import { Numeric, Choice } from '@/traffic/Fields'
import type { RoadEditor } from './useRoad'
import { laneName } from './LanePins'
import { DragHandle } from './DragHandle'
import { DraftLine } from './DraftLine'
import { navigate } from '@/store/camera'

export function curveKey(m: TurnOption) {
    return JSON.stringify([m.from, m.visit, m.lane, m.to, m.target_visit, m.target])
}
type Lengths = MovementCurve['handles']
function guide(j: JunctionSummary, m: TurnOption) {
    const entry = j.contacts.find(
        (c) => c.incoming && c.road === m.from && c.visit === m.visit && c.lane === m.lane,
    )
    const exit = j.contacts.find(
        (c) => !c.incoming && c.road === m.to && c.visit === m.target_visit && c.lane === m.target,
    )
    if (!entry || !exit) return
    const curve = j.curves.find(
        ({ link: l }) =>
            l.from === m.from &&
            l.to === m.to &&
            l.lane === m.lane &&
            l.target === m.target &&
            l.visits[0] === m.visit &&
            l.visits[1] === m.target_visit,
    )
    const d = toThree(entry.point).distanceTo(toThree(exit.point))
    const angle = entry.heading - exit.heading
    const lever = Math.max(
        0.1,
        Math.round(
            (10 * d) / (3 * Math.cos(Math.atan2(Math.sin(angle), Math.cos(angle)) / 4) ** 2),
        ) / 10,
    )
    const lengths: Lengths = curve?.handles ?? [lever, lever]
    return { entry, exit, curve, lengths }
}
export function changeCurve(j: JunctionSummary, m: TurnOption, handles?: Lengths) {
    const discard = guide(j, m)?.curve
    const curves = j.curves.filter((c) => c !== discard)
    if (handles)
        curves.push({
            link: {
                from: m.from,
                lane: m.lane,
                to: m.to,
                target: m.target,
                visits: [m.visit, m.target_visit],
            },
            handles,
            mid_offset: discard?.mid_offset,
            cycle_divider: discard?.cycle_divider,
        })
    return { kind: 'junction_curves' as const, id: j.id, curves }
}
const labels = ['Entry handle', 'Exit handle']
function replace(lengths: Lengths, i: number, v: number): Lengths {
    return i ? [lengths[0], v] : [v, lengths[1]]
}
export function Connections({ editor, j }: { editor: RoadEditor; j: JunctionSummary }) {
    const { t } = useTranslation()
    if (!j.geometry || j.read_only) return null
    const turns = j.movements
        .filter((m) => m.allowed && guide(j, m))
        .sort((a, b) => Number(a.from === a.to) - Number(b.from === b.to))
    if (!turns.length) return null
    const current = turns.find((m) => curveKey(m) === editor.curve)
    const m = current ?? turns[0]
    const g = guide(j, m)!
    function choose(k: string) {
        editor.setTool('select')
        editor.setLinkStart(undefined)
        editor.setCurve(k)
    }
    return (
        <details
            open={!!current}
            onToggle={(e) => {
                if (!e.currentTarget.open && current) editor.setCurve(undefined)
                if (e.currentTarget.open && !current) {
                    choose(curveKey(m))
                    navigate('focus', j.center, 50)
                }
            }}
        >
            <summary>
                {t('Connector shape')} {j.curves.length ? ' · ' + j.curves.length : ''}
            </summary>
            <fieldset className="connector-options" disabled={editor.pending}>
                <Choice
                    label={t('Movement path')}
                    choices={turns.map(curveKey)}
                    value={curveKey(m)}
                    set={choose}
                    display={(k) => {
                        const a = turns.find((v) => curveKey(v) === k)!
                        return (
                            a.from +
                            '/' +
                            laneName(a.lane) +
                            ' → ' +
                            a.to +
                            '/' +
                            laneName(a.target) +
                            (guide(j, a)?.curve ? ' •' : '')
                        )
                    }}
                />
                <p className="field-note">{t('Connector hint')}</p>
                {g.lengths.map((v, i) => (
                    <Numeric
                        key={i}
                        label={t(labels[i])}
                        value={v}
                        min={0.1}
                        max={150}
                        step={0.1}
                        unit="m"
                        set={(x) => editor.submit([changeCurve(j, m, replace(g.lengths, i, x))])}
                    />
                ))}
                <div className="flex gap-1">
                    <Button
                        size="xs"
                        variant="outline"
                        disabled={!g.curve}
                        onClick={() => editor.submit([changeCurve(j, m)])}
                    >
                        {t('Automatic')}
                    </Button>
                    <Button
                        size="xs"
                        variant="outline"
                        onClick={() =>
                            editor.submit([changeCurve(j, m, [g.lengths[0], g.lengths[0]])])
                        }
                    >
                        {t('Equal handles')}
                    </Button>
                </div>
            </fieldset>
        </details>
    )
}
export function ConnectorOverlay({ editor, center }: { editor: RoadEditor; center: Vector3 }) {
    const { t } = useTranslation()
    const [draft, set] = useState<Lengths>()
    const j = editor.junction
    const m = j?.movements.find((m) => m.allowed && curveKey(m) === editor.curve)
    if (!j || !m || editor.pending) return null
    const g = guide(j, m)
    if (!g) return null
    const ends = [g.entry, g.exit].map((c) => toThree(c.point).sub(center))
    const axes = [g.entry, g.exit].map((c, i) =>
        new Vector3(Math.cos(c.heading), 0, -Math.sin(c.heading)).multiplyScalar(i ? -1 : 1),
    )
    const handles = ends.map((a, i) => a.clone().addScaledVector(axes[i], (draft ?? g.lengths)[i]))
    const path = draft
        ? new CubicBezierCurve3(ends[0], handles[0], handles[1], ends[1]).getPoints(60)
        : m.path.map((p) => toThree(p).sub(center))
    if (draft && g.curve?.mid_offset) {
        const tangent = path[31].clone().sub(path[29]).normalize()
        const normal = new Vector3(tangent.z, 0, -tangent.x)
        path.forEach((point, i) => {
            const t = Math.min(i, 60 - i) / 30
            point.addScaledVector(normal, (g.curve?.mid_offset ?? 0) * t * t * (3 - 2 * t))
        })
    }
    return (
        <>
            <DraftLine points={path} color={draft ? '#ffbf33' : '#0bdcfb'} width={3} />
            {ends.map((origin, i) => {
                const next = (v: Vector3) =>
                    replace(
                        g.lengths,
                        i,
                        Math.min(
                            150,
                            Math.max(0.1, Math.round(v.clone().sub(origin).dot(axes[i]) * 10) / 10),
                        ),
                    )
                return (
                    <DragHandle
                        key={i}
                        label={t(labels[i])}
                        origin={origin}
                        point={handles[i]}
                        preview={(v) => set(v && next(v))}
                        commit={(v) => editor.submit([changeCurve(j, m, next(v))])}
                    />
                )
            })}
        </>
    )
}
