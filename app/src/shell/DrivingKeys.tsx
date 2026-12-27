import type { EntityKind } from '@/generated'
import { useTranslation } from 'react-i18next'

export const drivingBasics = [
    ['Throttle', 'W · ↑'],
    ['Brake', 'S · ↓'],
    ['Steering', 'A/D · ←/→'],
    ['Emergency brake', 'Space'],
] as const

const bindings = [
    ...drivingBasics,
    ['Reverse', 'R'],
    ['Turn indicators', 'Q / E'],
    ['Hazard lights', 'H'],
    ['Wipers', 'B'],
] as const

const walking = [
    ['Walk forward', 'W · ↑'],
    ['Walk backward', 'S · ↓'],
    ['Turn in place', 'A/D · ←/→'],
    ['Run forward', 'Shift + W'],
    ['Emergency brake', 'Space'],
] as const

const bikeBindings = bindings.filter(([action]) => action !== 'Wipers')

export function DrivingKeys({ kind, openBike }: { kind?: EntityKind; openBike?: boolean }) {
    const keys = kind === 'Pedestrian' ? walking : kind === 'Cyclist' ? drivingBasics : openBike ? bikeBindings : bindings
    const { t } = useTranslation()
    return (
        <div className="text-xs">
            <dl className="driving-keys grid gap-1.5">
                {keys.map(([name, key]) => (
                    <div key={name} className="flex items-center justify-between gap-3">
                        <dt className="text-muted-foreground">{t(name)}</dt>
                        <dd className="font-mono">{key === 'Space' ? t(key) : key}</dd>
                    </div>
                ))}
            </dl>
            <p className="mt-2 border-t pt-2 leading-relaxed text-muted-foreground">
                {t(kind === 'Pedestrian' ? 'Walk help' : kind === 'Cyclist' ? 'Cycle help' : 'Keyboard pressure')}
            </p>
        </div>
    )
}
