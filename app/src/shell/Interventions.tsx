import { useTranslation } from 'react-i18next'
import { i18n } from '@/i18n'
import { useState } from 'react'
import { Cone, Footprints, SkipForward, TrafficCone, TriangleAlert, Trash2 } from 'lucide-react'
import { toast } from 'sonner'
import { Button } from '@/components/ui/button'
import { Slider } from '@/components/ui/slider'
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
    HazardKind,
    JunctionSignalOverride,
    JunctionSignalSnapshot,
} from '@/generated'
import { useUI } from '@/store/uiStore'
import { frameBuffer } from '@/store/frameBuffer'
import { report, useFrameInfo, type WorkspaceData } from './useWorkspace'

function useWritable() {
    return useUI(
        (s) =>
            s.status === 'connected' &&
            !s.faulted &&
            s.role !== 'observer' &&
            (s.mode === 'simulate' || s.mode === 'drive'),
    )
}
function submit(data: WorkspaceData, command: Command) {
    data.client
        .submit(command)
        .then((reply) => {
            if (reply.type !== 'Snapshot') return
            const outcome = reply.result?.outcome
            if (outcome && typeof outcome === 'object' && 'SuddenCross' in outcome)
                toast(
                    outcome.SuddenCross.triggered
                        ? i18n.t('Crossing triggered')
                        : i18n.t('No eligible crossing participant'),
                )
        })
        .catch(report)
}
export function Takeover({ data, vehicle }: { data: WorkspaceData; vehicle: EntitySnapshot }) {
    const { t } = useTranslation()
    const f = useFrameInfo()
    const writable = useWritable()
    if (!f || !['EgoVehicle', 'BackgroundVehicle'].includes(vehicle.kind)) return null
    const ego = f.snapshot.entities.find((e) => e.id === f.ego_entity_id)
    const driving = vehicle.control_mode === 'ExternalControl'
    const disabled =
        !writable ||
        vehicle.motion_status !== 'Active' ||
        (ego?.control_mode !== 'CoreRuleCruise' && !driving)
    return (
        <Button
            size="xs"
            variant={driving ? 'secondary' : 'default'}
            disabled={disabled}
            onClick={() => {
                if (driving) data.driving.release()
                submit(data, {
                    SetEgoControlMode: {
                        entity_id: vehicle.id,
                        mode: driving ? 'CoreRuleCruise' : 'ExternalControl',
                    },
                })
            }}
        >
            {driving ? t('Hand Back') : t('Take Over')}
        </Button>
    )
}
export function Collision({ data, compact = false }: { data: WorkspaceData; compact?: boolean }) {
    const { t } = useTranslation()
    const f = useFrameInfo()
    const writable = useWritable()
    if (!f || !f.snapshot.active_contacts.length || f.ego_entity_id === null) return null
    const entity_id = f.ego_entity_id
    const impact = frameBuffer.impact()
    return (
        <div className={compact ? 'collision' : 'incident'}>
            <strong>
                <TriangleAlert size={15} /> {t('Contact lock')}
            </strong>
            <span>
                #{entity_id} ↔ {f.snapshot.active_contacts.map((c) => '#' + c.second).join(', ')}
            </span>
            {impact && (
                <span>
                    Δv {impact.relative_speed_mps.toFixed(1)} m/s · {impact.time_s.toFixed(2)} s
                </span>
            )}
            <Button
                variant="secondary"
                size="xs"
                disabled={!writable}
                onClick={() => submit(data, { ClearContact: { entity_id } })}
            >
                {t('Clear Contact')}
            </Button>
        </div>
    )
}

const overrides: Record<JunctionSignalOverride, string> = {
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
export function Signals({
    data,
    signal: s,
}: {
    data: WorkspaceData
    signal: JunctionSignalSnapshot
}) {
    const { t } = useTranslation()
    const writable = useWritable()
    const split = s.phasing_scheme === 'SplitApproach'
    const left = s.phasing_scheme === 'ProtectedLeft'
    const modes = Object.entries(overrides).filter(([key]) => {
        if (key === 'Auto' || key === 'HoldAllRed') return true
        if (key.includes('Approach')) return split
        return !split && (left || !key.includes('Left'))
    })
    const lights = [
        ['North', s.north_approach],
        ['South', s.south_approach],
        ['East', s.east_approach],
        ['West', s.west_approach],
    ]
    if (left) lights.push(['N/S left', s.north_south_left], ['E/W left', s.east_west_left])
    return (
        <div className="actions">
            <h4>{t('Signal phase')}</h4>
            <div className="flex justify-between items-center gap-1">
                <span>{t(s.phase)}</span>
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

const kinds: HazardKind[] = ['Cone', 'FallenCargo', 'Debris', 'Pothole']
export function Interventions({ data }: { data: WorkspaceData }) {
    const { t } = useTranslation()
    const f = useFrameInfo()
    const writable = useWritable()
    const [kind, choose] = useState<HazardKind>('Cone')
    const [distance, setDistance] = useState(15)
    const disabled = !writable || f?.ego_entity_id == null
    return (
        <section className="actions interventions">
            <h3>
                <TrafficCone />
                {t('Interventions')}
            </h3>
            <div className="field-line">
                <span>{t('Pedestrian')}</span>
                <Button
                    variant="secondary"
                    size="xs"
                    aria-label={t('Trigger Sudden Cross')}
                    disabled={disabled}
                    onClick={() => submit(data, 'TriggerSuddenCross')}
                >
                    <Footprints />
                    {t('Sudden cross')}
                </Button>
            </div>
            <h4>{t('Hazard ahead of ego')}</h4>
            <div className="field-line">
                <span>{t('Type')}</span>
                <Select
                    disabled={disabled}
                    value={kind}
                    onValueChange={(value) => {
                        const k = kinds.find((v) => v === value)
                        if (k) choose(k)
                    }}
                >
                    <SelectTrigger aria-label={t('Hazard type')} size="sm">
                        <SelectValue />
                    </SelectTrigger>
                    <SelectContent>
                        {kinds.map((k) => (
                            <SelectItem key={k} value={k}>
                                {t(k === 'FallenCargo' ? 'Fallen cargo' : k)}
                            </SelectItem>
                        ))}
                    </SelectContent>
                </Select>
            </div>
            <div className="field-line">
                <span>{t('Distance')}</span>
                <div className="flex gap-2 items-center">
                    <Slider
                        aria-label={t('Distance ahead')}
                        disabled={disabled}
                        value={[distance]}
                        min={4}
                        max={80}
                        step={1}
                        onValueChange={([d]) => setDistance(d)}
                    />
                    <code className="shrink-0">{distance} m</code>
                </div>
            </div>
            <div className="field-buttons">
                <Button
                    size="xs"
                    variant="secondary"
                    disabled={disabled}
                    aria-label={t('Spawn Hazard Ahead of Ego')}
                    onClick={() =>
                        submit(data, { SpawnHazardAheadOfEgo: { kind, distance_m: distance } })
                    }
                >
                    <Cone />
                    {t('Spawn')}
                </Button>
                <Button
                    size="xs"
                    variant="outline"
                    aria-label={t('Clear Hazards')}
                    disabled={!writable || !f?.snapshot.hazards.length}
                    onClick={() => submit(data, 'ClearHazards')}
                >
                    <Trash2 />
                    {t('Clear')}
                </Button>
            </div>
        </section>
    )
}
