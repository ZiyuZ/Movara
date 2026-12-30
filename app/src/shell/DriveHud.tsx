import { motorcycle } from '@/store/actorAssets'
import { useEffect, useState } from 'react'
import { indicatorLit, observedActor, sampleForRender } from '@/viewport/pose'
import { usePreferences } from '@/store/preferences'
import { nextCar, useUI } from '@/store/uiStore'
import { useTranslation } from 'react-i18next'
import {
    Bike, Car, Footprints, Radar, RectangleHorizontal,
    ArrowLeft,
    ArrowRight,
    TriangleAlert,
    Keyboard,
    CloudSun,
    CloudRain,
    CloudSnow,
    CloudFog,
    Moon,
} from 'lucide-react'
import { Button } from '@/components/ui/button'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { useCamera, changeView, cycleWipers, selectEntity } from '@/store/camera'
import { useInput } from '@/store/driving'
import { useFrameInfo, type WorkspaceData } from './useWorkspace'
import { Popover, PopoverTrigger, PopoverContent } from '@/components/ui/popover'
import type { Frame } from '@/generated'
import { Takeover, useWritable, submit } from './Interventions'
import { Hint } from './Actions'
import { DrivingKeys } from './DrivingKeys'
import { DoorControl } from './DoorControl'
import { useWeather, WeatherPresets } from '@/simulation/WeatherPresets'

function DriveWeather({ data, frame }: { data: WorkspaceData; frame: Frame }) {
    const { t } = useTranslation()
    const writable = useWritable()
    const [open, setOpen] = useState(false)
    const weather = useWeather(frame.project_id, open && writable)
    const { precipitation: rain, sun_elevation_deg, fog_visibility_m } = frame.snapshot.environment
    const Icon =
        rain !== 'None'
            ? 'Rain' in rain
                ? CloudRain
                : 'Snow' in rain
                  ? CloudSnow
                  : CloudFog
            : fog_visibility_m < 500
              ? CloudFog
              : sun_elevation_deg < 0
                ? Moon
                : CloudSun
    return (
        <Popover open={open && writable} onOpenChange={setOpen}>
            <PopoverTrigger asChild>
                <Button data-tour="weather" size="xs" variant="ghost" disabled={!writable}>
                    <Icon />
                    {t('Weather')}
                </Button>
            </PopoverTrigger>
            <PopoverContent
                side="top"
                sideOffset={10}
                className="w-72 p-0"
                aria-label={t('Weather presets')}
                onOpenAutoFocus={(e) => e.preventDefault()}
            >
                <div className="p-3 text-xs">
                    <div className="mb-2 font-medium">{t('Weather presets')}</div>
                    {weather.data ? (
                        <WeatherPresets
                            driving
                            env={frame.snapshot.environment}
                            weather={weather.data}
                            apply={(environment) => {
                                submit(data, { SetEnvironment: { environment } })
                                setOpen(false)
                            }}
                        />
                    ) : (
                        t(weather.isError ? 'Request failed' : 'Loading')
                    )}
                </div>
            </PopoverContent>
        </Popover>
    )
}

function WiperControl() {
    const { t } = useTranslation()
    const mode = useCamera((s) => s.wiper)
    useEffect(() => {
        function key(e: KeyboardEvent) {
            if (
                e.code !== 'KeyB' ||
                e.ctrlKey ||
                e.altKey ||
                e.metaKey ||
                e.repeat ||
                e.defaultPrevented ||
                document.querySelector('[role="dialog"]') ||
                (e.target instanceof Element &&
                    e.target.closest('input,select,textarea,[contenteditable],[role="combobox"]'))
            )
                return
            e.preventDefault()
            cycleWipers()
        }
        window.addEventListener('keydown', key)
        return () => window.removeEventListener('keydown', key)
    }, [])
    return (
        <Hint label={t('Cycle wipers')}>
            <Button
                variant="ghost"
                size="xs"
                onMouseDown={(e) => e.preventDefault()}
                onClick={cycleWipers}
            >
                {t('Wipers')} · {t(mode)}
            </Button>
        </Hint>
    )
}

function Gauges({
    manual,
    steering,
    braking,
}: {
    manual: boolean
    steering: number
    braking: boolean
}) {
    const { t } = useTranslation()
    const controls = useInput()
    const steer = manual ? controls.steer : Math.max(-1, Math.min(1, steering / 0.6))
    return (
        <div className="gauges">
            <span data-label={t('STR')} aria-label={t('Steering')}>
                <i
                    style={{
                        left: 50 - 46 * steer + '%',
                    }}
                />
            </span>
            <span data-label={t('THR')} aria-label={t('Throttle')}>
                <i style={{ width: (manual ? controls.throttle : 0) * 100 + '%' }} />
            </span>
            <span data-label={t('BRK')} aria-label={t('Brake')}>
                <i
                    style={{
                        width: (manual ? controls.brake : Number(braking)) * 100 + '%',
                    }}
                />
            </span>
        </div>
    )
}

export function DriveHud({ data, guided }: { data: WorkspaceData; guided?: boolean }) {
    const { t } = useTranslation()
    const f = useFrameInfo()
    const view = useCamera((s) => s.view)
    const mirror = usePreferences((s) => s.rearMirror)
    const drivePip = usePreferences((s) => s.drivePip)
    const { entityId, reviewing, sessionId, role, switchMode } = useUI()
    const vehicle = f && observedActor(f, entityId)
    if (!f || f.session_id !== sessionId)
        return (
            <div className="drive-bar">
                {sessionId || data.create.isPending ? (
                    t('Connecting to simulation')
                ) : (
                    <>
                        <span>{t('Simulation not started')}</span>
                        {role !== 'observer' && (
                            <Button size="xs" onClick={() => data.create.mutate('realtime')}>
                                {t('Start simulation')}
                            </Button>
                        )}
                    </>
                )}
            </div>
        )
    if (!vehicle)
        return (
            <div className="drive-bar">
                <span>{t('No vehicles available to drive')}</span>
                {!reviewing && role !== 'observer' && (
                    <Button size="xs" variant="outline" onClick={() => switchMode('traffic')}>
                        {t('Choose traffic plan')}
                    </Button>
                )}
                <DriveWeather data={data} frame={f} />
            </div>
        )
    const other = (kind: 'Pedestrian' | 'Cyclist') => {
        let first
        for (const e of f.snapshot.entities) {
            if (e.kind !== kind || e.id === vehicle.id || e.motion_status !== 'Active') continue
            if (e.id > vehicle.id) return e
            first ??= e
        }
        return first
    }
    const switches = [
        [Car, 'Switch vehicle', nextCar(f, vehicle.id)],
        [Bike, 'Switch cyclist', other('Cyclist')],
        [Footprints, 'Switch pedestrian', other('Pedestrian')],
    ] as const
    const openBike = motorcycle(vehicle.vehicle_body)
    const motor = vehicle.kind !== 'Pedestrian' && vehicle.kind !== 'Cyclist'
    const actorLabel =
        openBike && vehicle.vehicle_body
            ? vehicle.vehicle_body
            : motor
              ? vehicle.id === f.ego_entity_id
                  ? 'Ego'
                  : 'Watching'
              : (vehicle.rider?.kind ?? vehicle.kind)
    const manual = !reviewing && vehicle.control_mode === 'ExternalControl'
    const contact = vehicle.id === f.ego_entity_id && f.snapshot.static_contact
    const amber = indicatorLit(sampleForRender()?.time ?? f.sim_time)
        ? 'text-amber-500'
        : 'text-amber-500/40'
    return (
        <div className="drive-bar">
            {contact && (
                <span role="status" className="drive-contact">
                    {t(`Contact with ${contact.kind}`)}
                    {manual && motor && <span>{t('Contact recovery')}</span>}
                </span>
            )}
            <div className="drive-target">
                <span className="vehicle-tag">
                    {t(vehicle.vehicle_model ?? actorLabel)}{' '}
                    <bdi>#{vehicle.id}</bdi>
                </span>
                {switches.map(([Icon, label, next]) => next && (
                    <Hint
                        key={label}
                        label={manual ? t('Hand back to switch participant') : t(label)}
                    >
                        <span>
                            <Button
                                size="icon-xs"
                                aria-label={t(label)}
                                variant="ghost"
                                disabled={manual}
                                onMouseDown={(e) => e.preventDefault()}
                                onClick={() => {
                                    selectEntity(next.id)
                                    if (view !== 'hood' && view !== 'perspective') changeView('chase')
                                }}
                            >
                                <Icon />
                            </Button>
                        </span>
                    </Hint>
                ))}
            </div>
            <div className="drive-instruments">
                <b aria-label={t('Speed')}>
                    {Math.abs(vehicle.speed * 3.6).toFixed(0)} <small>km/h</small>
                </b>
                {motor ? (
                    <>
                        <strong>{vehicle.reverse_light ? 'R' : 'D'}</strong>
                        <Hint label={t('Indicator keys')}>
                            <span
                                className="flex items-center gap-1 text-muted-foreground"
                                aria-label={t('Indicator keys')}
                            >
                                <ArrowLeft
                                    size={15}
                                    className={vehicle.left_blinker ? amber : ''}
                                />
                                <TriangleAlert
                                    size={14}
                                    className={
                                        vehicle.left_blinker && vehicle.right_blinker
                                            ? 'text-red-500'
                                            : ''
                                    }
                                />
                                <ArrowRight
                                    size={15}
                                    className={vehicle.right_blinker ? amber : ''}
                                />
                            </span>
                        </Hint>
                        <Gauges
                            manual={manual}
                            steering={vehicle.steering_angle}
                            braking={vehicle.brake_light}
                        />
                    </>
                ) : (
                    <span>
                        {manual
                            ? t(vehicle.kind === 'Cyclist' ? 'Cycle keys' : 'Walk keys')
                            : t(vehicle.rider?.action ?? (vehicle.pedestrian_behavior
                                ? Object.keys(vehicle.pedestrian_behavior)[0]
                                : vehicle.kind))}
                    </span>
                )}
            </div>
            <ToggleGroup
                className="camera-choices"
                aria-label={t('View')}
                type="single"
                size="sm"
                value={view === 'ortho' ? 'perspective' : view}
                onMouseDown={(e) => e.preventDefault()}
                onValueChange={(v) => {
                    if (v === 'perspective') changeView(v, vehicle.id)
                    else if (v === 'chase' || v === 'hood') changeView(v)
                }}
            >
                <ToggleGroupItem value="chase">{t(motor ? 'Chase' : 'Follow actor')}</ToggleGroupItem>
                <ToggleGroupItem data-tour="hood" value="hood">{t(motor && !openBike ? 'Hood' : 'First person')}</ToggleGroupItem>
                <ToggleGroupItem value="perspective">{t('Free')}</ToggleGroupItem>
            </ToggleGroup>
            <div className="drive-actions">
                <DriveWeather key={f.run_id} data={data} frame={f} />
                <Hint label={t('Tactical map')}>
                    <Button
                        variant="ghost"
                        size="icon-xs"
                        aria-label={t('Tactical map')}
                        aria-pressed={drivePip}
                        className={drivePip ? 'bg-accent text-primary' : ''}
                        onMouseDown={(e) => e.preventDefault()}
                        onClick={() => usePreferences.setState({ drivePip: !drivePip })}
                    >
                        <Radar />
                    </Button>
                </Hint>
                {motor && !openBike && view === 'hood' && (
                    <Hint label={t('Rear-view mirrors')}>
                        <Button
                            variant="ghost"
                            size="icon-xs"
                            aria-label={t('Rear-view mirrors')}
                            aria-pressed={mirror}
                            className={mirror ? 'bg-accent text-primary' : ''}
                            onMouseDown={(e) => e.preventDefault()}
                            onClick={() => usePreferences.setState({ rearMirror: !mirror })}
                        >
                            <RectangleHorizontal />
                        </Button>
                    </Hint>
                )}
                {motor && !openBike && view === 'hood' && <WiperControl />}
            </div>
            <div className="drive-input">
                {manual && vehicle.vehicle_model && (
                    <DoorControl data={data} vehicle={vehicle} entities={f.snapshot.entities} />
                )}
                <Takeover data={data} vehicle={vehicle} launch={guided} />
                <Popover>
                    <PopoverTrigger asChild>
                        <Button
                            aria-label={t('Driving keys')}
                            title={t('Driving keys')}
                            size="icon-xs"
                            variant="ghost"
                        >
                            <Keyboard />
                        </Button>
                    </PopoverTrigger>
                    <PopoverContent
                        side="top"
                        align="end"
                        sideOffset={10}
                        className="w-56 p-3"
                        aria-label={t('Driving keys')}
                        onOpenAutoFocus={(e) => e.preventDefault()}
                    >
                        <div className="mb-2 text-xs font-medium">{t('Keyboard controls')}</div>
                        <DrivingKeys kind={vehicle.kind} openBike={openBike} />
                        {!manual && (
                            <p className="mt-2 border-t pt-2 text-xs text-muted-foreground">
                                {t('Take over to drive with the keyboard')}
                            </p>
                        )}
                    </PopoverContent>
                </Popover>
            </div>
        </div>
    )
}
