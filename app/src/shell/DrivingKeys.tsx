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

export function DrivingKeys() {
    const { t } = useTranslation()
    return (
        <div className="text-xs">
            <dl className="grid gap-1.5">
                {bindings.map(([name, key]) => (
                    <div key={name} className="flex items-center justify-between gap-3">
                        <dt className="text-muted-foreground">{t(name)}</dt>
                        <dd className="font-mono">{key === 'Space' ? t(key) : key}</dd>
                    </div>
                ))}
            </dl>
            <p className="mt-2 border-t pt-2 leading-relaxed text-muted-foreground">
                {t('Keyboard pressure')}
            </p>
        </div>
    )
}
