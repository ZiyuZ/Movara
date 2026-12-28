import { useTranslation } from 'react-i18next'
import { Crosshair } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import { Choice, Numeric, WeatherFields } from '@/traffic/Fields'
import { useUI } from '@/store/uiStore'
import { overrides, signalModes } from '@/shell/Interventions'
import type { EventAction, Frame, ScenarioEvent, TargetSelector } from '@/generated'
import { actions, action, effect, role, type Context } from './model'
import { JunctionField } from './TriggerFields'

type Props = {
    event: ScenarioEvent
    patch: (change: Partial<ScenarioEvent>) => void
    ctx: Context
    frame?: Frame
    picking: boolean
    pick: () => void
}
function Actor({ event, patch, frame }: Pick<Props, 'event' | 'patch' | 'frame'>) {
    const { t } = useTranslation()
    const selected = useUI((s) => s.entityId)
    const pedestrian = 'SuddenCross' in event.action
    const acceptable = frame?.snapshot.entities.find(
        (e) =>
            e.id === selected &&
            (pedestrian
                ? e.kind === 'Pedestrian' || e.kind === 'Cyclist'
                : e.kind === 'BackgroundVehicle'),
    )
    const { role: target, resolution } = event.target
    const id = typeof target === 'object' && 'EntityById' in target ? target.EntityById : null
    const set = (target: TargetSelector) => patch({ target })
    const bind = (n: number) => set({ role: { EntityById: n }, resolution: 'ExistingOnly' })
    const automatic = pedestrian
        ? 'Roadside actor'
        : 'CutIn' in event.action
          ? 'Adjacent vehicle'
          : 'LeadVehicle'
    return (
        <>
            <h4>{t('Participant')}</h4>
            <Choice
                label={t('Target selection')}
                choices={[automatic, 'EntityById']}
                value={id != null ? 'EntityById' : automatic}
                display={(v) => t(v)}
                set={(v) =>
                    v === 'EntityById' ? bind(acceptable?.id ?? 2) : set(role(event.action))
                }
            />
            {id != null ? (
                <Numeric
                    label={t('Participant ID')}
                    help={t('Entity binding note')}
                    min={1}
                    value={id}
                    set={bind}
                />
            ) : (
                <div className="field">
                    <span>{t('Allow spawn')}</span>
                    <Switch
                        aria-label={t('Allow spawn')}
                        size="sm"
                        checked={resolution === 'ExistingOrSpawn'}
                        onCheckedChange={(v) =>
                            set({
                                ...event.target,
                                resolution: v ? 'ExistingOrSpawn' : 'ExistingOnly',
                            })
                        }
                    />
                </div>
            )}
            {frame && (
                <Button
                    className="w-full"
                    variant="outline"
                    size="xs"
                    disabled={!acceptable}
                    onClick={() => acceptable && bind(acceptable.id)}
                >
                    {t('Use selection')} {acceptable && '#' + acceptable.id}
                </Button>
            )}
        </>
    )
}
export function ActionFields(props: Props) {
    const { event, patch, ctx, picking, pick } = props
    const { t } = useTranslation()
    const a = event.action
    const set = (action: EventAction) => patch({ action })
    const duration = (value: number, set: (n: number) => void) => (
        <Numeric label={t('Duration')} value={value} unit="s" step={0.1} set={set} />
    )
    function fields() {
        if ('CrossFromSide' in a) {
            const p = a.CrossFromSide
            const update = (change: Partial<typeof p>) =>
                set({ CrossFromSide: { ...p, ...change } })
            return (
                <>
                    <Choice
                        label={t('Participant')}
                        value={p.cyclist ? 'Cyclist' : 'Pedestrian'}
                        choices={['Pedestrian', 'Cyclist'] as const}
                        display={(s) => t(s)}
                        set={(kind) =>
                            update({
                                cyclist: kind === 'Cyclist',
                                speed_mps: kind === 'Cyclist' ? 4.5 : 1.6,
                            })
                        }
                    />
                    <Choice
                        label={t('From side')}
                        value={p.side}
                        choices={['Left', 'Right', 'Either'] as const}
                        display={(s) => t(s)}
                        set={(side) => update({ side })}
                    />
                    <Numeric
                        label={t('Distance ahead')}
                        help={t('Crossing placement hint')}
                        value={p.ahead_distance_m}
                        min={3}
                        max={100}
                        unit="m"
                        step={0.5}
                        set={(ahead_distance_m) => update({ ahead_distance_m })}
                    />
                    <Numeric
                        label={t('Crossing speed')}
                        value={p.speed_mps}
                        min={0.1}
                        max={5.2}
                        unit="m/s"
                        step={0.1}
                        set={(speed_mps) => update({ speed_mps })}
                    />
                </>
            )
        }
        if ('SuddenCross' in a) {
            const p = a.SuddenCross
            return (
                <>
                    <Numeric
                        label={t('Crossing speed')}
                        value={p.speed_mps ?? 3}
                        min={0.1}
                        max={5.2}
                        step={0.1}
                        unit="m/s"
                        set={(speed_mps) => set({ SuddenCross: { ...p, speed_mps } })}
                    />
                    <div className="field">
                        <span>{t('Include cyclists')}</span>
                        <Switch
                            size="sm"
                            aria-label={t('Include cyclists')}
                            checked={!!p.allow_cyclist}
                            onCheckedChange={(allow_cyclist) =>
                                set({ SuddenCross: { ...p, allow_cyclist } })
                            }
                        />
                    </div>
                </>
            )
        }
        if ('CutIn' in a) {
            const p = a.CutIn
            return (
                <>
                    <Choice
                        label={t('From side')}
                        value={p.side}
                        choices={['Left', 'Right', 'Either'] as const}
                        display={(s) => t(s)}
                        set={(side) => {
                            const target = event.target
                            patch({
                                action: { CutIn: { ...p, side } },
                                target:
                                    typeof target.role === 'object' &&
                                    'AdjacentVehicle' in target.role
                                        ? { ...target, role: { AdjacentVehicle: { side } } }
                                        : target,
                            })
                        }}
                    />
                    <Numeric
                        label={t('After cut-in braking')}
                        value={p.post_brake_mps2 ?? 0}
                        max={15}
                        step={0.1}
                        unit="m/s²"
                        set={(n) => set({ CutIn: { ...p, post_brake_mps2: n || null } })}
                    />
                </>
            )
        }
        if ('HardBrake' in a) {
            const p = a.HardBrake
            return (
                <>
                    <Numeric
                        label={t('Deceleration')}
                        min={0.1}
                        max={15}
                        unit="m/s²"
                        value={p.decel_mps2}
                        step={0.1}
                        set={(decel_mps2) => set({ HardBrake: { ...p, decel_mps2 } })}
                    />
                    <Numeric
                        label={t('Target speed')}
                        unit="m/s"
                        value={p.target_speed_mps}
                        step={0.1}
                        set={(target_speed_mps) => set({ HardBrake: { ...p, target_speed_mps } })}
                    />
                    {duration(p.hold_s, (hold_s) => set({ HardBrake: { ...p, hold_s } }))}
                </>
            )
        }
        if ('WeatherTransition' in a) {
            const p = a.WeatherTransition
            return (
                <>
                    {duration(p.transition_s, (transition_s) =>
                        set({ WeatherTransition: { ...p, transition_s } }),
                    )}
                    <WeatherFields
                        env={p.target}
                        weather={ctx.weather}
                        sky={(s) =>
                            set({ WeatherTransition: { ...p, target: { ...p.target, ...s } } })
                        }
                    />
                </>
            )
        }
        if ('SignalOverride' in a) {
            const p = a.SignalOverride
            const options = signalModes({
                phasing_scheme: ctx.junctions.get(p.junction_id) ?? 'TwoPhase',
            })
            return (
                <>
                    <JunctionField
                        ctx={ctx}
                        id={p.junction_id}
                        set={(junction_id) =>
                            set({
                                SignalOverride: { ...p, junction_id, override_mode: 'HoldAllRed' },
                            })
                        }
                    />
                    <Choice
                        label={t('Signal control')}
                        help={t('Signal transition note')}
                        value={p.override_mode}
                        choices={options.map(([k]) => k)}
                        display={(k) => t(overrides[k])}
                        set={(override_mode) => set({ SignalOverride: { ...p, override_mode } })}
                    />
                    <Numeric
                        label={t('Override window')}
                        value={p.duration_s ?? 0}
                        step={0.1}
                        hint="∞"
                        set={(v) => set({ SignalOverride: { ...p, duration_s: v || null } })}
                    />
                </>
            )
        }
        const p = a.SpawnHazard
        const pose = p.pose
        return (
            <>
                <Choice
                    label={t('Hazard type')}
                    value={p.kind}
                    choices={['Cone', 'Debris', 'FallenCargo', 'Pothole'] as const}
                    display={(s) => t(s)}
                    set={(kind) => set({ SpawnHazard: { ...p, kind } })}
                />
                <Choice
                    label={t('Placement')}
                    value={pose ? 'Coordinates' : 'Ahead of ego'}
                    choices={['Coordinates', 'Ahead of ego']}
                    display={(k) => t(k)}
                    set={(k) =>
                        set({
                            SpawnHazard:
                                k === 'Coordinates'
                                    ? {
                                          kind: p.kind,
                                          pose: { position: ctx.origin, yaw: 0, pitch: 0, roll: 0 },
                                      }
                                    : { kind: p.kind, ahead_distance_m: 18 },
                        })
                    }
                />
                {pose ? (
                    <>
                        <Button
                            className="my-1 w-full"
                            size="xs"
                            variant="outline"
                            aria-pressed={picking}
                            onClick={pick}
                        >
                            <Crosshair />
                            {t(picking ? 'Click on map' : 'Place on map')}
                        </Button>
                        {(['x', 'y', 'z'] as const).map((key) => (
                            <Numeric
                                key={key}
                                label={key.toUpperCase()}
                                min={-1e7}
                                value={pose.position[key]}
                                step={0.1}
                                unit="m"
                                set={(v) =>
                                    set({
                                        SpawnHazard: {
                                            ...p,
                                            pose: {
                                                ...pose,
                                                position: { ...pose.position, [key]: v },
                                            },
                                        },
                                    })
                                }
                            />
                        ))}
                        <Numeric
                            label={t('Yaw angle')}
                            min={-360}
                            max={360}
                            value={(pose.yaw * 180) / Math.PI}
                            unit="°"
                            set={(v) =>
                                set({
                                    SpawnHazard: {
                                        ...p,
                                        pose: { ...pose, yaw: (v * Math.PI) / 180 },
                                    },
                                })
                            }
                        />
                    </>
                ) : (
                    <Numeric
                        label={t('Distance ahead')}
                        min={0.1}
                        unit="m"
                        value={p.ahead_distance_m ?? 18}
                        step={0.5}
                        set={(ahead_distance_m) => set({ SpawnHazard: { ...p, ahead_distance_m } })}
                    />
                )}
            </>
        )
    }
    return (
        <>
            <h4>{t('Action')}</h4>
            <Choice
                label={t('Action type')}
                value={effect(a)}
                choices={actions.filter((k) => k !== 'SignalOverride' || ctx.junctions.size)}
                display={(k) => t(k)}
                set={(k) => {
                    const a = action(k, ctx)
                    patch({ action: a, target: role(a) })
                }}
            />
            {fields()}
            {('CutIn' in a || 'HardBrake' in a || 'SuddenCross' in a) && <Actor {...props} />}
        </>
    )
}
