import { useTranslation } from 'react-i18next'
import type { RoadSummary, SpeedBoard, NetworkView, BoardFace } from '@/generated'
import { staticFace, thumbnail } from '@/viewport/signFaces'
import type { RoadEditor } from './useRoad'
import { Choice, Numeric } from '@/traffic/Fields'
import { Button } from '@/components/ui/button'
import { navigate } from '@/store/camera'
import type { Vector3 } from 'three'
import { MapLabel } from '@/viewport/Labels'
import { toThree } from '@/lib/coords'
import { Trash2 } from 'lucide-react'

export function BoardSymbols({ view, center }: { view: NetworkView; center: Vector3 }) {
    return view.signals.map((s, i) => {
        const face = staticFace(s)
        if (!face) return null
        return (
            <MapLabel
                key={i}
                className="speed-board"
                icon={thumbnail(face)}
                position={toThree(s.position).sub(center)}
            />
        )
    })
}
const signs: (BoardFace | 'speed_limit' | 'end_speed_limit')[] = [
    'speed_limit',
    'end_speed_limit',
    'yield',
    'stop',
    'no_entry',
    'no_parking',
    'no_stopping',
    'keep_right',
    'straight_only',
    'cycle_path',
    'parking',
    'pedestrian_crossing',
]
export function SpeedBoards({ editor, road: r }: { editor: RoadEditor; road: RoadSummary }) {
    const { t } = useTranslation(),
        o = editor.options
    const choices = [...(r.right ? ['-1'] : []), ...(r.left ? ['1'] : [])]
    const side = choices.includes(String(o.boardSide)) ? o.boardSide : Number(choices[0])
    const sideName = (key: string) => t(key === '1' ? 'Left reverse' : 'Right forward')
    const boards = r.speed_boards
    const save = (boards: SpeedBoard[]) =>
        editor.submit([{ kind: 'speed_boards', id: r.id, boards }])
    return (
        <details>
            <summary>
                {t('Sign library')} · {boards.length}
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
                    unit="km/h"
                    set={(kph) => editor.configure({ ...o, kph })}
                />
                <div className="symbol-library">
                    {signs.map((kind) => (
                        <Button
                            key={kind}
                            variant="outline"
                            title={t(kind)}
                            aria-label={t(kind)}
                            aria-pressed={editor.tool === 'board' && o.face === kind}
                            onClick={() => {
                                editor.configure({ ...o, boardSide: side, face: kind })
                                editor.setTool('board')
                            }}
                        >
                            <img
                                width={27}
                                height={27}
                                alt=""
                                src={thumbnail(
                                    kind === 'speed_limit' ? { kind, mps: o.kph / 3.6 } : { kind },
                                )}
                            />
                        </Button>
                    ))}
                </div>
                <p className="field-note">{t('Sign help')}</p>
                {boards.map((b, i) => {
                    const change = (v: Partial<SpeedBoard>) => save(boards.with(i, { ...b, ...v }))
                    const lanes = r.lanes.filter((lane) => Math.sign(lane) === b.side)
                    const ranges = b.validity ?? []
                    const affects = (lane: number) =>
                        ranges.some(([lo, hi]) => lo <= lane && lane <= hi)
                    return (
                        <div key={i} className="library-row">
                            <div className="flex items-center justify-between">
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
                                    #{i + 1} ·{' '}
                                    {b.kph === null
                                        ? t(b.face ?? 'end_speed_limit')
                                        : b.kph + ' km/h'}
                                </Button>
                                <Button
                                    aria-label={t('Delete')}
                                    size="xs"
                                    variant="ghost"
                                    onClick={() => save(boards.toSpliced(i, 1))}
                                >
                                    <Trash2 />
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
                                set={(k) => {
                                    const side = Number(k)
                                    const validity: SpeedBoard['validity'] = ranges.map(
                                        ([lo, hi]) => [-hi, -lo],
                                    )
                                    if (b.side !== side)
                                        change({
                                            side,
                                            validity: validity.every(
                                                ([lo, hi]) =>
                                                    r.lanes.includes(lo) && r.lanes.includes(hi),
                                            )
                                                ? validity
                                                : [],
                                        })
                                }}
                            />
                            <div className="field">
                                <span>{t('Applies to lanes')}</span>
                                <div className="flex flex-wrap justify-end gap-1">
                                    <Button
                                        size="xs"
                                        variant={!ranges.length ? 'default' : 'outline'}
                                        aria-pressed={!ranges.length}
                                        onClick={() => change({ validity: [] })}
                                    >
                                        {t('All lanes')}
                                    </Button>
                                    {lanes.map((lane) => (
                                        <Button
                                            key={lane}
                                            size="xs"
                                            variant={affects(lane) ? 'default' : 'outline'}
                                            aria-pressed={affects(lane)}
                                            aria-label={t('Lane ID') + ' ' + lane}
                                            onClick={() =>
                                                change({
                                                    validity: lanes
                                                        .filter((n) => affects(n) !== (n === lane))
                                                        .map((n) => [n, n]),
                                                })
                                            }
                                        >
                                            {lane}
                                        </Button>
                                    ))}
                                </div>
                            </div>
                            <Numeric
                                label={t('Sign centre height')}
                                value={b.height_m ?? 2.36}
                                min={0.01}
                                unit="m"
                                step={0.05}
                                set={(height_m) => change({ height_m })}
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
