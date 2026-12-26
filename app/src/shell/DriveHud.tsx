import { useEffect } from 'react'
import { observedActor } from '@/viewport/pose'
import { useUI } from '@/store/uiStore'
import { useTranslation } from 'react-i18next'
import { ArrowLeft, ArrowRight, TriangleAlert, Keyboard } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { useCamera, changeView, cycleWipers } from '@/store/camera'
import { useInput } from '@/store/driving'
import { useFrameInfo, type WorkspaceData } from './useWorkspace'
import { Takeover } from './Interventions'
import { Hint } from './Actions'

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
            <Button variant="ghost" size="xs" onClick={cycleWipers}>
                {t('Wipers')} · {t(mode)}
            </Button>
        </Hint>
    )
}

export function DriveHud({ data }: { data: WorkspaceData }) {
    const { t } = useTranslation()
    const f = useFrameInfo()
    const view = useCamera((s) => s.view)
    const controls = useInput()
    const { entityId, mode, reviewing } = useUI()
    const vehicle = f && observedActor(f, entityId)
    if (!vehicle || (mode === 'simulate' && vehicle.id !== entityId)) return null
    const motor = vehicle.kind !== 'Pedestrian' && vehicle.kind !== 'Cyclist'
    const manual = !reviewing && vehicle.control_mode === 'ExternalControl'
    return (
        <div className="drive-bar">
            <span className="vehicle-tag">
                {vehicle.id === f?.ego_entity_id ? t('Ego') : t('Watching')}{' '}
                <bdi>#{vehicle.id}</bdi>
            </span>
            <b>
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
                                className={vehicle.left_blinker ? 'text-amber-500' : ''}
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
                                className={vehicle.right_blinker ? 'text-amber-500' : ''}
                            />
                        </span>
                    </Hint>
                    <div className="gauges">
                        <span data-label={t('STR')} aria-label={t('Steering')}>
                            <i
                                style={{
                                    left:
                                        50 -
                                        46 *
                                            Math.max(
                                                -1,
                                                Math.min(1, vehicle.steering_angle / 0.55),
                                            ) +
                                        '%',
                                }}
                            />
                        </span>
                        <span data-label={t('THR')} aria-label={t('Throttle')}>
                            <i style={{ width: (manual ? controls.throttle : 0) * 100 + '%' }} />
                        </span>
                        <span data-label={t('BRK')} aria-label={t('Brake')}>
                            <i
                                style={{
                                    width:
                                        (manual ? controls.brake : Number(vehicle.brake_light)) *
                                            100 +
                                        '%',
                                }}
                            />
                        </span>
                    </div>
                </>
            ) : (
                <span>
                    {t(
                        vehicle.pedestrian_behavior
                            ? Object.keys(vehicle.pedestrian_behavior)[0]
                            : vehicle.kind,
                    )}
                </span>
            )}
            <ToggleGroup
                className="camera-choices"
                type="single"
                size="sm"
                value={view === 'ortho' ? 'perspective' : view}
                onValueChange={(v) => {
                    if (v === 'chase' || v === 'hood' || v === 'perspective') changeView(v)
                }}
            >
                <ToggleGroupItem value="chase">{t('Chase')}</ToggleGroupItem>
                <ToggleGroupItem value="hood">{t('Hood')}</ToggleGroupItem>
                <ToggleGroupItem value="perspective">{t('Free')}</ToggleGroupItem>
            </ToggleGroup>
            {motor && view === 'hood' && <WiperControl />}
            {motor && (
                <>
                    <Takeover data={data} vehicle={vehicle} />
                    <Hint
                        label={
                            manual
                                ? t('Indicator keys') +
                                  ' · ' +
                                  t(
                                      'W · Throttle    S · Brake    A/D · Steer    R · Reverse    Space · Emergency brake',
                                  )
                                : t('Take over to drive with the keyboard')
                        }
                    >
                        <Button aria-label={t('Driving keys')} size="icon-xs" variant="ghost">
                            <Keyboard />
                        </Button>
                    </Hint>
                </>
            )}
        </div>
    )
}
