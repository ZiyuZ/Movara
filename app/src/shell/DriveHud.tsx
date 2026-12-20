import { useTranslation } from 'react-i18next'
import { Keyboard } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { useCamera, changeView } from '@/store/camera'
import { useInput } from '@/store/driving'
import { useFrameInfo, type WorkspaceData } from './useWorkspace'
import { Takeover } from './Interventions'
import { Hint } from './Actions'

export function DriveHud({ data }: { data: WorkspaceData }) {
    const { t } = useTranslation()
    const f = useFrameInfo()
    const view = useCamera((s) => s.view)
    const controls = useInput()
    const ego = f?.snapshot.entities.find((e) => e.id === f.ego_entity_id)
    if (!ego) return null
    const manual = ego.control_mode === 'ExternalControl'
    return (
        <div className="drive-bar">
            <span className="vehicle-tag">
                {t('Ego')} #{ego.id}
            </span>
            <b>
                {Math.abs(ego.speed * 3.6).toFixed(0)} <small>km/h</small>
            </b>
            <strong>{controls.reverse || ego.speed < -0.01 ? 'R' : 'D'}</strong>
            <div className="gauges">
                <span aria-label={t('Steering')}>
                    <i
                        style={{
                            left:
                                50 -
                                46 * Math.max(-1, Math.min(1, ego.steering_angle / 0.55)) +
                                '%',
                        }}
                    />
                </span>
                <span aria-label={t('Throttle')}>
                    <i style={{ width: controls.throttle * 100 + '%' }} />
                </span>
                <span aria-label={t('Brake')}>
                    <i style={{ width: controls.brake * 100 + '%' }} />
                </span>
            </div>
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
            <Takeover data={data} vehicle={ego} />
            <Hint
                label={
                    manual
                        ? t(
                              'W · Throttle    S · Brake    A/D · Steer    R · Reverse    Space · Emergency brake',
                          )
                        : t('Take over to drive with the keyboard')
                }
            >
                <Button aria-label={t('Driving keys')} size="icon-xs" variant="ghost">
                    <Keyboard />
                </Button>
            </Hint>
        </div>
    )
}
