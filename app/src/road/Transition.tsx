import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@/components/ui/button'
import { Choice, Numeric } from '@/traffic/Fields'
import type { LayoutEdit, RoadSummary } from '@/generated'
import type { RoadEditor } from './useRoad'
import { chain, type Link } from './chain'
import type { Section } from './Templates'

type Span = [number, number]
function runs({ road: r, reversed }: Link, from: number, to: number): Span[] {
    const result: Span[] = []
    const spans = r.width_spans.length ? r.width_spans : [[0, r.length]]
    for (const [a, b] of spans) {
        const start = Math.max(from, (reversed ? r.length - b : a) + 5)
        const end = Math.min(to, (reversed ? r.length - a : b) - 5)
        if (end - start >= 2) result.push([start, end])
    }
    return result.sort((a, b) => a[0] - b[0])
}
export function Transition({
    road,
    editor,
    section,
}: {
    road: RoadSummary
    editor: RoadEditor
    section: Section
}) {
    const { t } = useTranslation()
    const links = chain(editor.state?.roads ?? [], road)
    const [lane, choose] = useState('all')
    const [start, setStart] = useState(0),
        [end, setEnd] = useState<number>()
    const [desired, setWidth] = useState(3.75)
    const length = links.reduce((s, l) => s + l.road.length, 0)
    const finish = end ?? length
    const selected = lane === 'all' ? road.lanes : [Number(lane)]
    const match = lane !== 'all' || (section.left === road.left && section.right === road.right)
    let at = 0
    const steps = links.map((link) => {
        const intervals = runs(link, start - at, finish - at)
        at += link.road.length
        return { ...link, intervals }
    })
    const usable = steps.reduce((n, l) => n + l.intervals.reduce((s, [a, b]) => s + b - a, 0), 0)
    const edits: LayoutEdit[] = []
    let valid = match && usable > 0 && selected.length > 0
    if (valid)
        for (const id of selected) {
            const { road: first, reversed } = links[0]
            const widths = first.lane_profiles.find((p) => p.lane === (reversed ? -id : id))?.widths
            if (!widths?.length) {
                valid = false
                break
            }
            const initial = widths[reversed ? widths.length - 1 : 0][1]
            const target =
                lane === 'all'
                    ? section.widths[(id > 0 ? 0 : section.left) + Math.abs(id) - 1]
                    : desired
            if (!target || target < 1 || initial < 1) {
                valid = false
                break
            }
            let distance = 0
            for (const { road: r, reversed, intervals } of steps) {
                const local = reversed ? -id : id
                if (r.imported || r.read_only || !r.lanes.includes(local)) {
                    valid = false
                    break
                }
                const points: Span[] = []
                const add = (s: number) =>
                    points.push([
                        reversed ? r.length - s : s,
                        +(initial + ((target - initial) * distance) / usable).toFixed(4),
                    ])
                add(0)
                for (const [a, b] of intervals) {
                    add(a)
                    distance += b - a
                    add(b)
                }
                add(r.length)
                if (reversed) points.reverse()
                edits.push({ kind: 'lane_widths', road: r.id, lane: local, points })
            }
        }
    return (
        <details className="my-2">
            <summary>
                {t('Width transition')} · {links.length}
            </summary>
            <div className="font-mono field-note">
                {links.map((l) => 'R' + l.road.id + (l.reversed ? ' ←' : ' →')).join(' ')} ·{' '}
                {length.toFixed(1)} m
            </div>
            <Choice
                label={t('Lane')}
                value={lane}
                set={choose}
                choices={['all', ...road.lanes.map(String)]}
                display={(v) => (v === 'all' ? t('Template widths') : t('Lane') + ' ' + v)}
            />
            {lane !== 'all' && (
                <Numeric
                    label={t('End width')}
                    unit="m"
                    step={0.05}
                    min={1}
                    max={12}
                    value={desired}
                    set={setWidth}
                />
            )}
            <Numeric
                label={t('Transition start')}
                value={start}
                min={0}
                max={length}
                unit="m"
                set={setStart}
            />
            <Numeric
                label={t('Transition end')}
                value={finish}
                min={0}
                max={length}
                unit="m"
                set={setEnd}
            />
            <p className="field-note">
                {t(!match ? 'Match lane counts' : valid ? 'Transition help' : 'No transition room')}
            </p>
            <Button
                size="xs"
                className="w-full"
                variant="outline"
                disabled={editor.pending || !valid}
                onClick={() => editor.submit(edits)}
            >
                {t('Apply transition')} · {usable.toFixed(1)} m
            </Button>
        </details>
    )
}
