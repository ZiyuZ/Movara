import { notify, report } from '@/store/notices'
import { useTranslation } from 'react-i18next'
import { i18n } from '@/i18n'
import { CircleGauge, SkipForward, TriangleAlert } from 'lucide-react'
import { Button } from '@/components/ui/button'
import {
    Select,
    SelectTrigger,
    SelectValue,
    SelectContent,
    SelectItem,
} from '@/components/ui/select'
import type {
    Command,
    EntitySnapshot,
    JunctionSignalOverride,
    JunctionSignalSnapshot,
} from '@/generated'
import { useUI } from '@/store/uiStore'
import { preparingView, usePreparation } from '@/store/loading'
import { frameBuffer } from '@/store/frameBuffer'
import { useFrameInfo, type WorkspaceData } from './useWorkspace'

export function useWritable() {
    return useUI(
        (s) =>
            s.status === 'connected' &&
            !s.faulted &&
            !s.reviewing &&
            s.role !== 'observer' &&
            (s.mode === 'simulate' || s.mode === 'drive'),
    )
}
export function submit(data: WorkspaceData, command: Command) {
    data.client
        .submit(command)
        .then((reply) => {
            if (reply.type !== 'Snapshot') return
            const outcome = reply.result?.outcome
            if (outcome && typeof outcome === 'object' && 'SuddenCross' in outcome)
                notify(
                    'info',
                    outcome.SuddenCross.triggered
                        ? i18n.t('Crossing triggered')
                        : i18n.t('No eligible crossing participant'),
                )
        })
        .catch(report)
}
export function Takeover({ data, vehicle, launch }: {
    data: WorkspaceData
    vehicle: EntitySnapshot
    launch?: boolean
}) {
    const { t } = useTranslation()
    const f = useFrameInfo()
    const writable = useWritable()
    const simulate = useUI((s) => s.mode === 'simulate')
    const preparing = usePreparation(preparingView)
    if (!f) return null
    const ego = f.snapshot.entities.find((e) => e.id === f.ego_entity_id)
    const driving = vehicle.control_mode === 'ExternalControl'
    const ready = launch && f.tick === 0 && f.paused && !driving && f.mode === 'realtime'
    const disabled =
        !writable ||
        (ready && (preparing || f.waiting_for_view)) ||
        (driving && !!vehicle.doors) ||
        vehicle.motion_status !== 'Active' ||
        (!!ego && ego.control_mode !== 'CoreRuleCruise' && !driving)
    return (
        <Button
            size="xs"
            variant={driving ? 'secondary' : 'default'}
            disabled={disabled}
            onMouseDown={(ev) => {
                // Keep driving keys (Space emergency brake) from activating this button.
                if (!simulate) ev.preventDefault()
            }}
            onClick={(ev) => {
                // Release focus when entering or leaving manual drive so Space never
                // accidentally triggers Hand Back in an emergency.
                ev.currentTarget.blur()
                if (simulate) {
                    useUI.getState().switchMode('drive')
                    if (driving) return
                }
                if (driving) data.driving.release()
                if (ready) {
                    // Never let the AI move while the operator is still loading the view.
                    data.client
                        .submit({ SetEgoControlMode: { entity_id: vehicle.id, mode: 'ExternalControl' } })
                        .then((reply) => {
                            if (reply.type === 'Snapshot' && useUI.getState().runId === f.run_id &&
                                reply.snapshot.entities.some((e) => e.id === vehicle.id &&
                                    e.control_mode === 'ExternalControl'))
                                return data.client.setPaused(false)
                        })
                        .catch(report)
                    return
                }
                submit(data, {
                    SetEgoControlMode: {
                        entity_id: vehicle.id,
                        mode: driving ? 'CoreRuleCruise' : 'ExternalControl',
                    },
                })
            }}
        >
            <CircleGauge />
            {simulate
                ? t(driving ? 'drive' : 'Drive and take over')
                : driving
                  ? t('Hand Back')
                  : t(ready ? 'Take over and go' : 'Take Over')}
        </Button>
    )
}
export function Collision({ data }: { data: WorkspaceData }) {
    const { t } = useTranslation()
    const f = useFrameInfo()
    const writable = useWritable()
    if (!f || !f.snapshot.active_contacts.length || f.ego_entity_id === null) return null
    const entity_id = f.ego_entity_id
    const impact = frameBuffer.impact()
    return (
        <div className="collision" role="status">
            <strong>
                <TriangleAlert size={15} /> {t('Contact lock')}
            </strong>
            <span>
                #{entity_id} ↔ {f.snapshot.active_contacts.map((c) => '#' + c.second).join(', ')}
            </span>
            {impact && (
                <span>
                    {t('Closing speed at impact')} {(impact.relative_speed_mps * 3.6).toFixed(1)} km/h · {impact.time_s.toFixed(2)} s
                </span>
            )}
            {writable && (
                <Button
                    variant="secondary"
                    size="xs"
                    onClick={() => submit(data, { ClearContact: { entity_id } })}
                >
                    {t('Clear Contact')}
                </Button>
            )}
        </div>
    )
}

export const overrides: Record<JunctionSignalOverride, string> = {
    Auto: 'Automatic',
    HoldAllRed: 'Hold all red',
    HoldNorthSouthGreen: 'North–south green',
    HoldEastWestGreen: 'East–west green',
    HoldNorthSouthLeftGreen: 'North–south left',
    HoldEastWestLeftGreen: 'East–west left',
    HoldNorthApproachGreen: 'North green',
    HoldSouthApproachGreen: 'South green',
    HoldEastApproachGreen: 'East green',
    HoldWestApproachGreen: 'West green',
}
export function signalModes(s: Pick<JunctionSignalSnapshot, 'phasing_scheme'>) {
    const split = s.phasing_scheme === 'SplitApproach'
    const left = s.phasing_scheme === 'ProtectedLeft'
    return (Object.entries(overrides) as [JunctionSignalOverride, string][]).filter(([key]) => {
        if (key === 'Auto' || key === 'HoldAllRed') return true
        if (s.phasing_scheme === 'Custom') return false
        if (key.includes('Approach')) return split
        return !split && (left || !key.includes('Left'))
    })
}
export function Signals({
    data,
    signal: s,
}: {
    data: WorkspaceData
    signal: JunctionSignalSnapshot
}) {
    const { t } = useTranslation()
    const writable = useWritable()
    const left = s.phasing_scheme === 'ProtectedLeft'
    const modes = signalModes(s)
    const lights = [
        ['North', s.north_approach],
        ['South', s.south_approach],
        ['East', s.east_approach],
        ['West', s.west_approach],
    ]
    if (s.phasing_scheme === 'Custom')
        lights.push(
            ['North left', s.approach_left[0]],
            ['South left', s.approach_left[1]],
            ['East left', s.approach_left[2]],
            ['West left', s.approach_left[3]],
            ['Walk NS', s.walk_north_south],
            ['Walk EW', s.walk_east_west],
        )
    if (left) lights.push(['N/S left', s.north_south_left], ['E/W left', s.east_west_left])
    return (
        <div className="actions">
            <h4>{t('Signal phase')}</h4>
            <div className="flex justify-between items-center gap-1">
                <span>
                    {s.stage_index != null ? s.stage_index + 1 + ' · ' : null}
                    {t(s.phase)}
                </span>
                <code>{s.remaining_s === null ? t('Held') : s.remaining_s.toFixed(1) + ' s'}</code>
            </div>
            <div className="signal-grid">
                {lights.map(([name, color]) => (
                    <span key={name} aria-label={t(name) + ' ' + t(color)}>
                        <i className={color} />
                        {t(name)}
                    </span>
                ))}
            </div>
            <Button
                variant="secondary"
                size="xs"
                disabled={!writable || !s.phase.endsWith('Green')}
                onClick={() =>
                    submit(data, { AdvanceJunctionSignalPhase: { junction_id: s.junction_id } })
                }
            >
                <SkipForward />
                {t('Next Phase')}
            </Button>
            <div className="field-line">
                <span>{t('Control')}</span>
                <Select
                    disabled={!writable}
                    value={s.override_mode}
                    onValueChange={(key) => {
                        const override_mode = Object.keys(overrides).find(
                            (k): k is JunctionSignalOverride => k === key,
                        )
                        if (override_mode)
                            submit(data, {
                                SetJunctionSignal: {
                                    junction_id: s.junction_id,
                                    timing: s.timing,
                                    override_mode,
                                },
                            })
                    }}
                >
                    <SelectTrigger size="sm" aria-label={t('Signal control')}>
                        <SelectValue />
                    </SelectTrigger>
                    <SelectContent>
                        {modes.map(([v, label]) => (
                            <SelectItem value={v} key={v}>
                                {t(label)}
                            </SelectItem>
                        ))}
                    </SelectContent>
                </Select>
            </div>
        </div>
    )
}
