import { DoorOpen } from 'lucide-react'
import { useTranslation } from 'react-i18next'
import { Button } from '@/components/ui/button'
import { Popover, PopoverTrigger, PopoverContent } from '@/components/ui/popover'
import { usePreferences } from '@/store/preferences'
import { slots } from '@/viewport/vehicleDoors'
import { submit, useWritable } from './Interventions'
import type { EntitySnapshot } from '@/generated'
import type { WorkspaceData } from './useWorkspace'
import { pickupStatus } from './pickupStatus'
import { PickupNote } from './PickupNote'

export function DoorControl({
    data,
    vehicle,
    entities,
}: {
    data: WorkspaceData
    vehicle: EntitySnapshot
    entities: EntitySnapshot[]
}) {
    const { t } = useTranslation()
    const writable = useWritable()
    const geometry = usePreferences((s) => s.modelQuality === 'geometry')
    const bus = vehicle.vehicle_model === 'HigerA10'
    const active = vehicle.doors
    const pickup = pickupStatus(vehicle, entities)
    const stopped = Math.abs(vehicle.speed) <= 0.01
    return (
        <Popover>
            <PopoverTrigger asChild>
                <Button size="xs" variant={active ? 'secondary' : 'ghost'} aria-label={t('Doors')}>
                    <DoorOpen className={active ? 'text-amber-500' : ''} />
                    {t('Doors')}
                </Button>
            </PopoverTrigger>
            <PopoverContent
                side="top"
                align="end"
                className="w-56 p-3 text-xs"
                onOpenAutoFocus={(e) => e.preventDefault()}
            >
                <strong>{t(vehicle.vehicle_model!)}</strong>
                <div className="grid grid-cols-2 gap-1 my-2">
                    {slots.map((door, i) => {
                        if (bus && i % 2 === 0) return null
                        const open = active?.requested[i] ?? false
                        const progress = active?.fraction[i] ?? 0
                        const label = bus
                            ? t(i === 1 ? 'Bus front door' : 'Bus rear door')
                            : t(door)
                        return (
                            <Button
                                key={door}
                                size="sm"
                                aria-label={label}
                                disabled={!writable || (!stopped && !open)}
                                aria-pressed={open}
                                variant={open ? 'default' : 'outline'}
                                className={
                                    door === 'RearRight' && pickup?.action === 'Open rear right'
                                        ? 'ring-2 ring-emerald-500'
                                        : undefined
                                }
                                onClick={() =>
                                    submit(data, {
                                        SetEgoDoor: { entity_id: vehicle.id, door, open: !open },
                                    })
                                }
                            >
                                {label}
                                {progress > 0 && progress < 1 && (
                                    <small>{Math.round(progress * 100)}%</small>
                                )}
                            </Button>
                        )
                    })}
                </div>
                {pickup ? (
                    <PickupNote status={pickup} />
                ) : (
                    <span className="text-muted-foreground">
                        {t(
                            !stopped
                                ? 'Stop before opening the door'
                                : active
                                  ? 'Close doors to drive'
                                  : 'Select a door',
                        )}
                    </span>
                )}
                {geometry && (
                    <p className="text-muted-foreground">{t('Detailed models show doors')}</p>
                )}
            </PopoverContent>
        </Popover>
    )
}
