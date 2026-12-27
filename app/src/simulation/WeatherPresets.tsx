import { useQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { getTrafficPlans } from '@/api/http'
import { Button } from '@/components/ui/button'
import type { EnvironmentState } from '@/generated'

export function useWeather(id: string, enabled = true) {
    return useQuery({
        queryKey: ['traffic', id],
        queryFn: () => getTrafficPlans(id),
        select: (state) => state.weather,
        staleTime: 60000,
        enabled,
    })
}

const weatherPresets = [
    'Clear',
    'Overcast',
    'Rain',
    'Snow',
    'Fog',
    'Sandstorm',
    'Dusk',
    'Night',
] as const

export function WeatherPresets({
    env,
    weather,
    apply,
    driving,
}: {
    env: EnvironmentState
    weather: Record<string, EnvironmentState>
    apply: (env: EnvironmentState) => void
    driving?: boolean
}) {
    const { t } = useTranslation()
    const current = JSON.stringify(env)
    return (
        <div className="weather-options grid grid-cols-4 gap-1">
            {weatherPresets.map((name) => (
                <Button
                    key={name}
                    variant="outline"
                    size="xs"
                    className="aria-pressed:bg-primary aria-pressed:text-primary-foreground"
                    aria-pressed={current === JSON.stringify(weather[name])}
                    onMouseDown={(event) => {
                        if (driving) event.preventDefault()
                    }}
                    onClick={() => apply(weather[name])}
                >
                    {t(name === 'Clear' ? 'Sunny' : name === 'Sandstorm' ? 'Dust' : name)}
                </Button>
            ))}
        </div>
    )
}
