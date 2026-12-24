import { useTranslation } from 'react-i18next'
import { Trash2 } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Choice, Numeric } from '@/traffic/Fields'
import { arrowOutline } from '@/viewport/arrows'
import { navigate } from '@/store/camera'
import type { LaneStencil, PavementKind, RoadSummary } from '@/generated'
import { laneName } from './LanePins'
import type { RoadEditor } from './useRoad'
const icons: PavementKind[] = [
    'arrow_through',
    'arrow_left',
    'arrow_right',
    'arrow_left_through',
    'arrow_through_right',
    'arrow_left_right',
    'arrow_left_through_right',
    'arrow_uturn',
    'arrow_through_uturn',
    'arrow_left_uturn',
    'arrow_merge_left',
    'arrow_merge_right',
    'stop_text',
]
export function Stencils({ editor, road: r }: { editor: RoadEditor; road: RoadSummary }) {
    const { t } = useTranslation(),
        o = editor.options
    const list = r.stencils
    const save = (stencils: LaneStencil[]) =>
        editor.submit([{ kind: 'lane_stencils', id: r.id, stencils }])
    const lane = r.lanes.includes(o.paintLane) ? o.paintLane : r.lanes[0]
    function place(paintKind: PavementKind) {
        editor.configure({ ...o, paintKind, paintLane: lane })
        editor.setTool('stencil')
    }
    const laneField = (value: number, set: (n: number) => void) => (
        <Choice
            label={t('Lane')}
            choices={r.lanes.map(String)}
            display={(v) => laneName(Number(v))}
            value={String(value)}
            set={(v) => set(Number(v))}
        />
    )
    return (
        <details>
            <summary>
                {t('Marking library')} · {list.length}
            </summary>
            <fieldset disabled={editor.pending}>
                {laneField(lane, (paintLane) => editor.configure({ ...o, paintLane }))}
                <Numeric
                    label={t('Length')}
                    min={1}
                    max={9}
                    step={0.1}
                    unit="m"
                    value={o.paintLength}
                    set={(paintLength) => editor.configure({ ...o, paintLength })}
                />
                <div className="symbol-library">
                    {icons.map((k) => (
                        <Button
                            key={k}
                            aria-label={t(k)}
                            title={t(k)}
                            variant="outline"
                            aria-pressed={editor.tool === 'stencil' && o.paintKind === k}
                            onClick={() => place(k)}
                        >
                            {k === 'stop_text' ? (
                                'STOP'
                            ) : (
                                <svg viewBox="-1.05 -1.7 2.1 3.4">
                                    <polygon
                                        points={arrowOutline(k)
                                            .map((p) => [-p.y, -p.x].join(','))
                                            .join(' ')}
                                        fill="currentColor"
                                    />
                                </svg>
                            )}
                        </Button>
                    ))}
                </div>
                <div className="flex gap-1">
                    <Input
                        className="min-w-0 h-6"
                        maxLength={12}
                        aria-label={t('Road text')}
                        value={o.paintText}
                        onChange={(e) => editor.configure({ ...o, paintText: e.target.value })}
                    />
                    <Button
                        size="xs"
                        variant="outline"
                        disabled={!o.paintText.trim()}
                        onClick={() => place('other_stencil')}
                    >
                        {t('Place text')}
                    </Button>
                </div>
                <p className="field-note">{t('Paint help')}</p>
                {list.map((m, i) => {
                    const change = (v: Partial<LaneStencil>) => save(list.with(i, { ...m, ...v }))
                    return (
                        <div key={i} className="library-row">
                            <div className="flex justify-between">
                                <Button
                                    size="xs"
                                    variant="ghost"
                                    onClick={() =>
                                        navigate(
                                            'focus',
                                            r.path[
                                                Math.round(
                                                    (m.station / r.length) * (r.path.length - 1),
                                                )
                                            ],
                                            42,
                                        )
                                    }
                                >
                                    #{i + 1} · {m.text || t(m.kind)}
                                </Button>
                                <Button
                                    size="xs"
                                    variant="ghost"
                                    aria-label={t('Delete')}
                                    onClick={() => save(list.toSpliced(i, 1))}
                                >
                                    <Trash2 />
                                </Button>
                            </div>
                            {laneField(m.lane, (lane) => change({ lane }))}
                            <Numeric
                                label={t('Station')}
                                value={m.station}
                                unit="m"
                                step={0.1}
                                max={r.length}
                                set={(station) => change({ station })}
                            />
                            <Numeric
                                label={t('Length')}
                                value={m.length}
                                unit="m"
                                step={0.1}
                                min={1}
                                max={9}
                                set={(length) => change({ length })}
                            />
                            {m.kind === 'other_stencil' && (
                                <Input
                                    key={m.text}
                                    aria-label={t('Road text')}
                                    defaultValue={m.text}
                                    maxLength={12}
                                    onKeyDown={(e) => {
                                        if (e.key === 'Enter') e.currentTarget.blur()
                                    }}
                                    onBlur={(e) => {
                                        const text = e.currentTarget.value.trim()
                                        e.currentTarget.value = m.text
                                        if (text && text !== m.text) change({ text })
                                    }}
                                />
                            )}
                        </div>
                    )
                })}
            </fieldset>
        </details>
    )
}
