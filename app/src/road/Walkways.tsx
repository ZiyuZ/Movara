import { useTranslation } from 'react-i18next'
import { Button } from '@/components/ui/button'
import { Numeric } from '@/traffic/Fields'
import type { RoadSummary } from '@/generated'
import type { RoadEditor } from './useRoad'
import { navigate } from '@/store/camera'
export function Walkways({ editor, road: r }: { editor: RoadEditor; road: RoadSummary }) {
    const { t } = useTranslation()
    const apply = (crossings: RoadSummary['crossings'], auto_width = r.crossing_width) =>
        editor.submit([{ kind: 'road_crosswalks', id: r.id, auto_width, crossings }])
    return (
        <details>
            <summary>
                {t('Walkway design')} · {r.crossings.length}
            </summary>
            <fieldset disabled={editor.pending}>
                {r.walk_widths.map(
                    (w, i) =>
                        w > 0 && (
                            <Numeric
                                key={i}
                                label={t(i ? 'Right walk width' : 'Left walk width')}
                                unit="m"
                                value={w}
                                min={1}
                                max={12}
                                step={0.1}
                                set={(v) =>
                                    editor.submit([
                                        {
                                            kind: 'road_sidewalks',
                                            id: r.id,
                                            left: i ? r.walk_widths[0] || 2 : v,
                                            right: i ? v : r.walk_widths[1] || 2,
                                        },
                                    ])
                                }
                            />
                        ),
                )}
                {r.crossing_width !== null && (
                    <Numeric
                        label={t('Junction walk width')}
                        unit="m"
                        value={r.crossing_width}
                        min={0.5}
                        max={12}
                        step={0.1}
                        set={(v) => apply(r.crossings, v)}
                    />
                )}
                <Button
                    size="xs"
                    variant="outline"
                    disabled={!r.sidewalks.every(Boolean)}
                    onClick={() => editor.setTool('crosswalk')}
                >
                    {t('Add midblock crossing')}
                </Button>
                <p className="field-note">{t('Walkway help')}</p>
                {r.crossings.map(([s, w], i) => (
                    <div key={i} className="border-t my-1">
                        <div className="flex justify-between">
                            <Button
                                size="xs"
                                variant="ghost"
                                onClick={() =>
                                    navigate(
                                        'focus',
                                        r.path[Math.round((s / r.length) * (r.path.length - 1))],
                                        36,
                                    )
                                }
                            >
                                #{i + 1} · {t('Focus')}
                            </Button>
                            <Button
                                size="xs"
                                variant="ghost"
                                onClick={() => apply(r.crossings.toSpliced(i, 1))}
                            >
                                {t('Delete')}
                            </Button>
                        </div>
                        <Numeric
                            label={t('Station')}
                            step={0.1}
                            unit="m"
                            min={w / 2}
                            max={r.length - w / 2}
                            value={s}
                            set={(v) => apply(r.crossings.with(i, [v, w]))}
                        />
                        <Numeric
                            label={t('Crosswalk width')}
                            step={0.1}
                            unit="m"
                            min={0.5}
                            max={12}
                            value={w}
                            set={(v) => apply(r.crossings.with(i, [s, v]))}
                        />
                    </div>
                ))}
            </fieldset>
        </details>
    )
}
