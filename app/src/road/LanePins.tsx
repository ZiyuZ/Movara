import type { Vector3 } from 'three'
import { useTranslation } from 'react-i18next'
import type {
    JunctionSummary,
    LaneContact,
    LayoutEdit,
    MovementRule,
    TurnOption,
} from '@/generated'
import { MapLabel } from '@/viewport/Labels'
import { toThree } from '@/lib/coords'
import type { RoadEditor } from './useRoad'

export const laneName = (lane: number) => (lane > 0 ? 'L' : 'R') + Math.abs(lane)
export function manualEdit(
    j: JunctionSummary,
    remove?: TurnOption,
    add?: MovementRule,
): LayoutEdit {
    const links = j.movements
        .filter((m) => m.manual && m !== remove)
        .map<MovementRule>((m) => ({
            visits: [m.visit, m.target_visit],
            from: m.from,
            lane: m.lane,
            to: m.to,
            target: m.target,
        }))
    if (add) links.push(add)
    return { kind: 'junction_movements', id: j.id, links }
}
export function LanePins({
    editor,
    junction: j,
    center,
}: {
    editor: RoadEditor
    junction: JunctionSummary
    center: Vector3
}) {
    const { t } = useTranslation()
    const src = editor.linkStart
    if (editor.pending) return null
    function pin(c: LaneContact) {
        const label = c.road + '/' + laneName(c.lane)
        const key = JSON.stringify([c.road, c.visit, c.lane, c.incoming])
        const position = toThree(c.point).sub(center)
        if (c.incoming) {
            if (src && src !== c) return null
            return (
                <MapLabel
                    key={key}
                    title={label}
                    position={position}
                    label={laneName(c.lane)}
                    className="lane-pin"
                    onPick={() => editor.setLinkStart(src ? null : c)}
                />
            )
        }
        if (
            !src ||
            (c.road === src.road &&
                c.visit === src.visit &&
                Math.sign(c.lane) !== Math.sign(src.lane))
        )
            return null
        const match = j.movements.find(
            (m) =>
                m.from === src.road &&
                m.visit === src.visit &&
                m.lane === src.lane &&
                m.to === c.road &&
                m.target_visit === c.visit &&
                m.target === c.lane,
        )
        if (match?.allowed) return null
        return (
            <MapLabel
                key={key}
                position={position}
                title={(match ? t('Restore movement') : t('Connect lanes')) + ' · ' + label}
                label={laneName(c.lane)}
                className="lane-pin outlet"
                onPick={() => {
                    if (match)
                        editor.submit([
                            {
                                kind: 'junction_turns',
                                id: j.id,
                                prohibited: j.movements
                                    .filter((m) => !m.allowed && m.id !== match.id)
                                    .map((m) => m.id),
                            },
                        ])
                    else
                        editor.submit([
                            manualEdit(j, undefined, {
                                visits: [src.visit, c.visit],
                                from: src.road,
                                lane: src.lane,
                                to: c.road,
                                target: c.lane,
                            }),
                        ])
                }}
            />
        )
    }
    return j.contacts.map(pin)
}
