import { report } from '@/store/notices'
import { useRef, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { Zap, X } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Hint } from '@/shell/Actions'
import { submit, useWritable, overrides, signalModes } from '@/shell/Interventions'
import { type WorkspaceData } from '@/shell/useWorkspace'
import { getTrafficPlans } from '@/api/http'
import { Choice, Numeric, WeatherFields, WalkingFields, weatherPresets } from '@/traffic/Fields'
import { useUI } from '@/store/uiStore'
import type {
    Command,
    EnvironmentState,
    EventAction,
    Frame,
    HazardKind,
    JunctionSignalOverride,
    LaneSide,
    ScenarioEvent,
    Trigger,
} from '@/generated'
import '@/traffic/traffic.css'

const actions = [
    'SuddenCross',
    'CutIn',
    'WeatherTransition',
    'SignalOverride',
    'HardBrake',
    'SpawnHazard',
] as const
const conditions = [
    'Manual',
    'AtTime',
    'AfterDelay',
    'TraveledDistance',
    'EnterZone',
    'LeaveZone',
    'NearJunction',
    'SpeedRange',
] as const
type Context = {
    frame: Frame
    weather: Record<string, EnvironmentState>
    send: (command: Command) => void
    writable: boolean
}

function Designer({ frame, weather, send, writable }: Context) {
    const { t } = useTranslation()
    const [action, choose] = useState<(typeof actions)[number]>('SuddenCross')
    const [condition, when] = useState<(typeof conditions)[number]>('Manual')
    const [weatherName, sky] = useState<(typeof weatherPresets)[number]>('Rain')
    const [side, direction] = useState<LaneSide>('Either')
    const [kind, hazard] = useState<HazardKind>('Cone')
    const [override, hold] = useState<JunctionSignalOverride>('HoldAllRed')
    const [name, rename] = useState('')
    const [time, at] = useState(10)
    const [distance, away] = useState(20)
    const [duration, length] = useState(4)
    const [placement, locate] = useState<'Ahead of ego' | 'Coordinates'>('Ahead of ego')
    const [position, move] = useState({ x: 0, y: 0, z: 0 })
    const fixed = placement === 'Coordinates'
    const [ahead, place] = useState(15)
    const [speed, walk] = useState(3)
    const [decel, brake] = useState(5)
    const [x, setX] = useState(0),
        [y, setY] = useState(0)
    const selected = useUI((s) => s.junctionId)
    const [junction, select] = useState(selected)
    const signals = frame.snapshot.junction_signals
    const signal = signals.find((s) => s.junction_id === junction) ?? signals[0]
    const modes = signal ? signalModes(signal) : []
    const control = modes.find(([k]) => k === override) ? override : 'HoldAllRed'
    const registrations = frame.snapshot.event_statuses ?? []
    const suggested = t(action) + ' ' + (registrations.length + 1)
    const id = name.trim() || suggested
    const duplicate = registrations.some((e) => e.id === id)
    function register() {
        const event: ScenarioEvent = {
            id,
            trigger: trigger(),
            target: { role: 'WorldLocation' },
            action: effect(),
        }
        if (action === 'SuddenCross')
            event.target = { role: 'RoadsidePedestrianOrCyclist', resolution: 'ExistingOrSpawn' }
        if (action === 'CutIn')
            event.target = {
                role: { AdjacentVehicle: { side } },
                filter: { ahead_only: true },
                resolution: 'ExistingOrSpawn',
            }
        if (action === 'HardBrake')
            event.target = { role: 'LeadVehicle', resolution: 'ExistingOrSpawn' }
        send({ RegisterScenarioEvents: { events: [event] } })
        rename('')
    }
    function trigger(): Trigger {
        switch (condition) {
            case 'Manual':
                return 'Manual'
            case 'AtTime':
                return { AtTime: { time_s: time } }
            case 'AfterDelay':
                return { AfterDelay: { delay_s: time } }
            case 'TraveledDistance':
                return { TraveledDistance: { distance_m: distance } }
            case 'NearJunction':
                return { NearJunction: { junction_id: signal.junction_id, radius_m: distance } }
            case 'SpeedRange':
                return { SpeedRange: { min_mps: time } }
            default: {
                const zone = { shape: { Circle: { center: { x, y }, radius_m: distance } } }
                return condition === 'EnterZone' ? { EnterZone: zone } : { LeaveZone: zone }
            }
        }
    }
    function effect(): EventAction {
        switch (action) {
            case 'SuddenCross':
                return { SuddenCross: { speed_mps: speed } }
            case 'CutIn':
                return { CutIn: { side } }
            case 'HardBrake':
                return { HardBrake: { decel_mps2: decel, target_speed_mps: 0, hold_s: duration } }
            case 'WeatherTransition':
                return {
                    WeatherTransition: { target: weather[weatherName], transition_s: duration },
                }
            case 'SpawnHazard':
                return {
                    SpawnHazard: fixed
                        ? { kind, pose: { position, yaw: 0, pitch: 0, roll: 0 } }
                        : { kind, ahead_distance_m: ahead },
                }
            case 'SignalOverride':
                return {
                    SignalOverride: {
                        junction_id: signal.junction_id,
                        override_mode: control,
                        duration_s: duration,
                    },
                }
        }
    }
    const bySignal = action === 'SignalOverride' || condition === 'NearJunction'
    const zone = condition === 'EnterZone' || condition === 'LeaveZone'
    return (
        <>
            {writable && (
                <div className="flex gap-1 pb-2">
                    <Button
                        variant="secondary"
                        size="xs"
                        className="flex-1"
                        disabled={frame.ego_entity_id == null}
                        onClick={() => send('TriggerSuddenCross')}
                    >
                        {t('Sudden cross')}
                    </Button>
                    <Button
                        variant="outline"
                        size="xs"
                        className="flex-1"
                        disabled={!frame.snapshot.hazards.length}
                        onClick={() => send('ClearHazards')}
                    >
                        {t('Clear Hazards')}
                    </Button>
                </div>
            )}
            <h4>
                {t('Registered events')} · {registrations.length}
            </h4>
            {registrations.map((e) => (
                <div className="event-row" key={e.id}>
                    <span className="min-w-0 break-words">{e.id}</span>
                    <small>{t(e.phase)}</small>
                    {writable &&
                        (e.phase === 'Armed' || e.phase === 'Queued' || e.phase === 'Running') && (
                            <>
                                {e.phase === 'Armed' && (
                                    <Hint label={t('Trigger now')}>
                                        <Button
                                            size="icon-xs"
                                            variant="ghost"
                                            aria-label={t('Trigger now')}
                                            onClick={() =>
                                                send({
                                                    TriggerScenarioEventNow: { event_id: e.id },
                                                })
                                            }
                                        >
                                            <Zap />
                                        </Button>
                                    </Hint>
                                )}
                                <Hint label={t('Cancel')}>
                                    <Button
                                        variant="ghost"
                                        size="icon-xs"
                                        aria-label={t('Cancel')}
                                        onClick={() =>
                                            send({ CancelScenarioEvent: { event_id: e.id } })
                                        }
                                    >
                                        <X />
                                    </Button>
                                </Hint>
                            </>
                        )}
                </div>
            ))}
            {writable && (
                <>
                    <h4>{t('New event')}</h4>
                    <label>
                        {t('Event ID')}
                        <Input
                            value={name}
                            placeholder={suggested}
                            onChange={(e) => rename(e.target.value)}
                        />
                    </label>
                    <Choice
                        label={t('Action')}
                        choices={actions}
                        display={(s) => t(s)}
                        value={action}
                        set={choose}
                    />
                    {action === 'SuddenCross' && (
                        <Numeric
                            label={t('Speed')}
                            value={speed}
                            unit="m/s"
                            min={0.1}
                            max={5.2}
                            step={0.1}
                            set={walk}
                        />
                    )}
                    {action === 'CutIn' && (
                        <Choice<LaneSide>
                            label={t('From side')}
                            choices={['Either', 'Left', 'Right']}
                            display={(s) => t(s)}
                            value={side}
                            set={direction}
                        />
                    )}
                    {action === 'HardBrake' && (
                        <Numeric
                            label={t('Deceleration')}
                            value={decel}
                            unit="m/s²"
                            min={0.1}
                            step={0.1}
                            set={brake}
                        />
                    )}
                    {action === 'WeatherTransition' && (
                        <Choice
                            label={t('Weather')}
                            choices={weatherPresets}
                            display={(s) => t(s === 'Clear' ? 'Sunny' : s)}
                            value={weatherName}
                            set={sky}
                        />
                    )}
                    {action === 'SpawnHazard' && (
                        <>
                            <Choice<HazardKind>
                                label={t('Hazard type')}
                                choices={['Cone', 'Debris', 'FallenCargo', 'Pothole']}
                                display={(k) => t(k === 'FallenCargo' ? 'Fallen cargo' : k)}
                                value={kind}
                                set={hazard}
                            />
                            <Choice
                                label={t('Placement')}
                                choices={['Ahead of ego', 'Coordinates'] as const}
                                value={placement}
                                set={locate}
                                display={(s) => t(s)}
                            />
                            {fixed ? (
                                (['x', 'y', 'z'] as const).map((axis) => (
                                    <Numeric
                                        key={axis}
                                        label={axis.toUpperCase()}
                                        unit="m"
                                        step={0.1}
                                        min={-1e8}
                                        value={position[axis]}
                                        set={(v) => move((p) => ({ ...p, [axis]: v }))}
                                    />
                                ))
                            ) : (
                                <Numeric
                                    label={t('Distance ahead')}
                                    value={ahead}
                                    unit="m"
                                    min={1}
                                    set={place}
                                />
                            )}
                            <Button
                                variant="secondary"
                                size="xs"
                                className="w-full mt-1"
                                disabled={!fixed && frame.ego_entity_id == null}
                                onClick={() =>
                                    send(
                                        fixed
                                            ? { SpawnHazard: { kind, position, yaw: 0 } }
                                            : {
                                                  SpawnHazardAheadOfEgo: {
                                                      kind,
                                                      distance_m: ahead,
                                                  },
                                              },
                                    )
                                }
                            >
                                {t('Place now')}
                            </Button>
                        </>
                    )}
                    {bySignal &&
                        (signal ? (
                            <Choice
                                label={t('Junction')}
                                value={String(signal.junction_id)}
                                choices={signals.map((s) => String(s.junction_id))}
                                set={(v) => select(Number(v))}
                            />
                        ) : (
                            <p>{t('No controlled junctions')}</p>
                        ))}
                    {action === 'SignalOverride' && signal && (
                        <Choice
                            label={t('Signal control')}
                            value={control}
                            choices={modes.map(([k]) => k)}
                            display={(k) => t(overrides[k])}
                            set={hold}
                        />
                    )}
                    {['WeatherTransition', 'SignalOverride', 'HardBrake'].includes(action) && (
                        <Numeric
                            label={t('Duration')}
                            value={duration}
                            unit="s"
                            min={0.1}
                            step={0.1}
                            set={length}
                        />
                    )}
                    <Choice
                        label={t('Trigger')}
                        choices={conditions}
                        value={condition}
                        display={(s) => t(s)}
                        set={when}
                    />
                    {['AtTime', 'AfterDelay', 'SpeedRange'].includes(condition) && (
                        <Numeric
                            label={t(condition === 'SpeedRange' ? 'Minimum speed' : 'Time')}
                            value={time}
                            unit={condition === 'SpeedRange' ? 'm/s' : 's'}
                            step={0.1}
                            set={at}
                        />
                    )}
                    {zone && (
                        <>
                            <Numeric
                                label="X"
                                value={x}
                                min={-1e8}
                                unit="m"
                                step={0.1}
                                set={setX}
                            />
                            <Numeric
                                label="Y"
                                value={y}
                                min={-1e8}
                                unit="m"
                                step={0.1}
                                set={setY}
                            />
                        </>
                    )}
                    {(zone || condition === 'TraveledDistance' || condition === 'NearJunction') && (
                        <Numeric
                            label={t(zone ? 'Radius' : 'Distance')}
                            unit="m"
                            min={0.1}
                            step={0.1}
                            value={distance}
                            set={away}
                        />
                    )}
                    {duplicate && <p>{t('Event ID in use')}</p>}
                    <Button
                        className="w-full mt-2"
                        size="xs"
                        disabled={duplicate || (bySignal && !signal)}
                        onClick={register}
                    >
                        {t('Register event')}
                    </Button>
                </>
            )}
        </>
    )
}

export function ScenarioPanel({
    data,
    frame,
    panel,
}: {
    data: WorkspaceData
    frame: Frame
    panel: string
}) {
    const { t } = useTranslation()
    const writable = useWritable()
    const id = frame.project_id
    const query = useQuery({
        queryKey: ['traffic', id],
        queryFn: () => getTrafficPlans(id),
        staleTime: 60000,
    })
    const weather = query.data?.weather
    function send(cmd: Command) {
        if (writable) submit(data, cmd)
    }
    if (!weather) return <p className="p-3">{query.isError ? t('Request failed') : t('Loading')}</p>

    return (
        <div className="traffic-fields">
            {panel === 'Pedestrians' ? (
                <fieldset disabled={!writable} inert={!writable}>
                    <LiveWalking key={frame.run_id} data={data} frame={frame} />
                    <p className="field-note">{t('Session policy note')}</p>
                </fieldset>
            ) : panel === 'Events' ? (
                <Designer key={frame.run_id} {...{ weather, frame, writable, send }} />
            ) : (
                <fieldset disabled={!writable} inert={!writable}>
                    <h4>{t('Weather presets')}</h4>
                    <LiveWeather
                        key={frame.run_id + String(writable)}
                        frame={frame}
                        weather={weather}
                        data={data}
                    />
                </fieldset>
            )}
        </div>
    )
}

function LiveWalking({ data, frame }: { data: WorkspaceData; frame: Frame }) {
    const [preview, show] = useState<{
        policy: Frame['snapshot']['walking_policy']
        version: number
    }>()
    const policy =
        preview && preview.version > frame.snapshot.state_version
            ? preview.policy
            : frame.snapshot.walking_policy
    const seq = useRef(0)
    async function patch(change: Partial<typeof policy>) {
        const id = ++seq.current
        const next = { ...policy, ...change }
        show({ policy: next, version: Infinity })
        try {
            const ack = await data.client.submit({ SetWalkingPolicy: { policy: next } })
            if (id === seq.current)
                show({ policy: ack.snapshot.walking_policy, version: ack.snapshot.state_version })
        } catch (error) {
            if (id === seq.current) {
                show(undefined)
                report(error)
            }
        }
    }
    return <WalkingFields policy={policy} patch={patch} />
}

// The inspector samples snapshots at low frequency. Keep the last write visible until
// its acknowledged version has reached the inspector, even while the clock is paused.
function LiveWeather({
    frame,
    weather,
    data,
}: Pick<Context, 'frame' | 'weather'> & { data: WorkspaceData }) {
    const pending = useRef<EnvironmentState | null>(null)
    const [preview, show] = useState<{ env: EnvironmentState; version: number }>()
    const env =
        preview && preview.version > frame.snapshot.state_version
            ? preview.env
            : frame.snapshot.environment
    async function change(patch: Partial<EnvironmentState>) {
        const next = { ...(pending.current ?? env), ...patch }
        pending.current = next
        show({ env: next, version: Infinity })
        try {
            const ack = await data.client.submit({ SetEnvironment: { environment: next } })
            if (pending.current === next)
                show({ env: ack.snapshot.environment, version: ack.snapshot.state_version })
        } catch (error) {
            if (pending.current === next) {
                show(undefined)
                report(error)
            }
        } finally {
            if (pending.current === next) pending.current = null
        }
    }
    return <WeatherFields env={env} weather={weather} sky={change} />
}
