import { useTranslation } from 'react-i18next'
import type { RoadSummary, SpeedBoard, NetworkView } from '@/generated'
import type { RoadEditor } from './useRoad'
import { Choice, Numeric } from '@/traffic/Fields'
import { Button } from '@/components/ui/button'
import { navigate } from '@/store/camera'
import type { Vector3 } from 'three'
import { MapLabel } from '@/viewport/Labels'
import { toThree } from '@/lib/coords'

export function BoardSymbols({ view, center }: { view: NetworkView; center: Vector3 }) {
    return view.signals.map((s, i) => {
        if (s.sign?.kind !== 'speed_limit' && s.sign?.kind !== 'end_speed_limit') return null
        const kph = s.sign.kind === 'speed_limit' ? Math.round(s.sign.mps * 3.6) : null
        return (
            <MapLabel
                key={i}
                className={'speed-board' + (kph ? '' : ' end-limit')}
                label={kph ? String(kph) : '╱'}
                position={toThree(s.position).sub(center)}
            />
        )
    })
}
export function SpeedBoards({ editor, road: r }: { editor: RoadEditor; road: RoadSummary }) {
    const { t } = useTranslation()
    const o = editor.options
    const choices = [...(r.right ? ['-1'] : []), ...(r.left ? ['1'] : [])]
    const side = choices.includes(String(o.boardSide)) ? o.boardSide : Number(choices[0])
    const sideName = (key: string) => t(key === '1' ? 'Left reverse' : 'Right forward')
    const boards = r.speed_boards
    const save = (boards: SpeedBoard[]) =>
        editor.submit([{ kind: 'speed_boards', id: r.id, boards }])
    return (
        <details>
            <summary>
                {t('Speed signs')} · {boards.length}
            </summary>
            <fieldset disabled={editor.pending}>
                <Choice
                    label={t('Carriageway')}
                    choices={choices}
                    value={String(side)}
                    display={sideName}
                    set={(k) => editor.configure({ ...o, boardSide: Number(k) })}
                />
                <Numeric
                    label={t('Posted limit')}
                    value={o.kph}
                    min={5}
                    max={160}
                    step={5}
                    unit="km/h"
                    set={(kph) => editor.configure({ ...o, kph })}
                />
                <div className="flex gap-1 flex-wrap my-1">
                    {[false, true].map((end) => (
                        <Button
                            size="xs"
                            key={String(end)}
                            variant="outline"
                            onClick={() => {
                                editor.configure({ ...o, boardSide: side, limitEnd: end })
                                editor.setTool('board')
                            }}
                        >
                            {t(end ? 'Place end sign' : 'Place limit')}
                        </Button>
                    ))}
                </div>
                {boards.map((b, i) => {
                    const change = (v: Partial<SpeedBoard>) => save(boards.with(i, { ...b, ...v }))
                    return (
                        <div className="border-t my-1" key={i}>
                            <div className="flex justify-between">
                                <Button
                                    size="xs"
                                    variant="ghost"
                                    onClick={() =>
                                        navigate(
                                            'focus',
                                            r.path[
                                                Math.round(
                                                    (b.station / r.length) * (r.path.length - 1),
                                                )
                                            ],
                                            42,
                                        )
                                    }
                                >
                                    #{i + 1} · {b.kph === null ? t('End limit') : b.kph + ' km/h'}
                                </Button>
                                <Button
                                    size="xs"
                                    variant="ghost"
                                    onClick={() => save(boards.toSpliced(i, 1))}
                                >
                                    {t('Delete')}
                                </Button>
                            </div>
                            <Numeric
                                label={t('Station')}
                                step={0.1}
                                min={0.5}
                                max={r.length - 0.5}
                                value={b.station}
                                unit="m"
                                set={(station) => change({ station })}
                            />
                            <Choice
                                label={t('Carriageway')}
                                choices={choices}
                                value={String(b.side)}
                                display={sideName}
                                set={(k) => change({ side: Number(k) })}
                            />
                            {b.kph !== null && (
                                <Numeric
                                    label={t('Posted limit')}
                                    value={b.kph}
                                    min={5}
                                    max={160}
                                    unit="km/h"
                                    set={(kph) => change({ kph })}
                                />
                            )}
                        </div>
                    )
                })}
            </fieldset>
        </details>
    )
}
