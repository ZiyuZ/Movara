import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Input } from '@/components/ui/input'
import { Button } from '@/components/ui/button'
import { Slider } from '@/components/ui/slider'
import {
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue,
} from '@/components/ui/select'
import type {
    TrafficPlan,
    TrafficModelPreset,
    EnvironmentState,
    PhasingScheme,
    JunctionTiming,
    Precipitation,
} from '@/generated'
import type { Editor } from './Workspace'

type Field<T> = { label: string; value: T; set: (v: T) => void }
export function Numeric({
    label,
    value,
    set,
    min = 0,
    max = Number.MAX_SAFE_INTEGER,
    step = 1,
    unit,
    hint,
}: Field<number> & { unit?: string; min?: number; max?: number; step?: number; hint?: string }) {
    const [draft, type] = useState<string>()
    return (
        <label>
            <span>{label}</span>
            <span className="quantity">
                <Input
                    aria-label={label}
                    inputMode="decimal"
                    value={draft ?? value}
                    onChange={(ev) => type(ev.target.value)}
                    onKeyDown={(ev) => {
                        if (ev.key === 'Enter') ev.currentTarget.blur()
                        if (ev.key === 'Escape') type(undefined)
                    }}
                    onBlur={() => {
                        if (draft?.trim() && Number.isFinite(Number(draft))) {
                            const v = Math.min(
                                max,
                                Math.max(
                                    min,
                                    Number((Math.round(Number(draft) / step) * step).toFixed(5)),
                                ),
                            )
                            if (v !== value) set(v)
                        }
                        type(undefined)
                    }}
                />
                <small>{unit ?? (value === 0 && draft === undefined ? hint : '')}</small>
            </span>
        </label>
    )
}
export function Choice<T extends string>({
    label,
    value,
    set,
    choices,
    display,
}: Field<T> & { choices: readonly T[]; display?: (v: T) => string }) {
    return (
        <div className="field">
            <span>{label}</span>
            <Select
                value={value}
                onValueChange={(v) => {
                    const item = choices.find((c) => c === v)
                    if (item) set(item)
                }}
            >
                <SelectTrigger size="sm" aria-label={label}>
                    <SelectValue />
                </SelectTrigger>
                <SelectContent position="popper">
                    {choices.map((c) => (
                        <SelectItem key={c} value={c}>
                            {display ? display(c) : c}
                        </SelectItem>
                    ))}
                </SelectContent>
            </Select>
        </div>
    )
}
function Range({ label, value, set }: Field<number>) {
    const [draft, move] = useState<number>()
    const percent = draft ?? Math.round(value * 100)
    return (
        <div className="field">
            <span>{label}</span>
            <span className="flex items-center gap-1">
                <Slider
                    aria-label={label}
                    value={[percent]}
                    onValueChange={([v]) => move(v)}
                    onValueCommit={([v]) => {
                        move(undefined)
                        set(v / 100)
                    }}
                />
                <small className="w-10 text-right">{percent}%</small>
            </span>
        </div>
    )
}
export function TimingFields({
    timing: v,
    change,
}: {
    timing: JunctionTiming
    change: (v: JunctionTiming) => void
}) {
    const { t } = useTranslation()
    const field = (
        key: Exclude<keyof JunctionTiming, 'phasing_scheme' | 'right_turn_on_red'>,
        label: string,
        min: number,
        max: number,
    ) => (
        <Numeric
            label={label}
            min={min}
            max={max}
            step={0.1}
            unit="s"
            value={v[key]}
            set={(n) => change({ ...v, [key]: n })}
        />
    )
    return (
        <>
            <h4>{t('Signal timing')}</h4>
            <Choice<PhasingScheme>
                label={t('Phasing')}
                value={v.phasing_scheme}
                set={(phasing_scheme) => change({ ...v, phasing_scheme })}
                choices={['TwoPhase', 'ProtectedLeft', 'SplitApproach']}
                display={(s) => t(s)}
            />
            {field('min_green_s', t('Minimum green'), 4, Math.min(v.ns_green_s, v.ew_green_s))}
            {field('ns_green_s', t('N–S green'), v.min_green_s, 90)}
            {field('ew_green_s', t('E–W green'), v.min_green_s, 90)}
            {v.phasing_scheme === 'ProtectedLeft' && (
                <>
                    {field('ns_left_green_s', t('N–S left'), 3, 60)}
                    {field('ew_left_green_s', t('E–W left'), 3, 60)}
                </>
            )}
            {field('yellow_s', t('Yellow time'), 1, 8)}
            {field('all_red_s', t('All red'), 0, 5)}
            {field('offset_s', t('Offset'), -3600, 3600)}
        </>
    )
}
const modelNames = {
    IdmStandard: 'IDM',
    IdmCautious: 'IDM · Cautious',
    IdmAggressive: 'IDM · Aggressive',
    MovaraNative: 'Movara',
    CarlaTm: 'CARLA TM',
    Krauss: 'Krauss',
    Gipps: 'Gipps',
}
export function PlanFields({
    plan: p,
    update,
    weather,
}: {
    plan: TrafficPlan
    update: Editor['update']
    weather: Record<string, EnvironmentState>
}) {
    const { t } = useTranslation()
    const d = p.drivers
    const env = p.environment
    const patch = (v: Partial<TrafficPlan>) => update((p) => ({ ...p, ...v }))
    const driver = (v: Partial<typeof d>) =>
        update((p) => ({ ...p, drivers: { ...p.drivers, ...v } }))
    const sky = (v: Partial<EnvironmentState>) =>
        update((p) => ({ ...p, environment: { ...p.environment, ...v } }))
    return (
        <>
            <h4>{t('Population')}</h4>
            <Numeric
                label={t('Target vehicles')}
                value={p.cars}
                max={100}
                set={(cars) => patch({ cars })}
            />
            <Numeric
                label={t('Target pedestrians')}
                value={p.pedestrians ?? 0}
                max={300}
                set={(pedestrians) => patch({ pedestrians })}
            />
            <Numeric label={t('Random seed')} value={p.seed} set={(seed) => patch({ seed })} />
            <h4>{t('Driving model')}</h4>
            <Choice<TrafficModelPreset>
                label={t('Model')}
                value={p.model}
                choices={[
                    'MovaraNative',
                    'IdmStandard',
                    'Krauss',
                    'CarlaTm',
                    'Gipps',
                    'IdmCautious',
                    'IdmAggressive',
                ]}
                display={(s) => t(modelNames[s])}
                set={(model) => patch({ model })}
            />
            <Range
                label={t('Heterogeneity')}
                value={d.heterogeneity}
                set={(heterogeneity) => driver({ heterogeneity })}
            />
            <Numeric
                label={t('Cruise speed')}
                unit="m/s"
                step={0.1}
                min={0.1}
                value={d.cruise_speed_mps}
                set={(cruise_speed_mps) => driver({ cruise_speed_mps })}
            />
            <Numeric
                label={t('Spawn clearance')}
                unit="m"
                step={0.1}
                min={0.1}
                value={d.min_spawn_clearance_m}
                set={(min_spawn_clearance_m) => driver({ min_spawn_clearance_m })}
            />
            <h4>{t('Initial weather')}</h4>
            <WeatherFields env={env} weather={weather} sky={sky} />
        </>
    )
}
export const weatherPresets = ['Clear', 'Overcast', 'Rain', 'Snow', 'Fog', 'Dusk', 'Night'] as const

export function WeatherFields({
    env,
    weather,
    sky,
}: {
    env: EnvironmentState
    weather: Record<string, EnvironmentState>
    sky: (change: Partial<EnvironmentState>) => void
}) {
    const { t } = useTranslation()
    const rain = env.precipitation
    const kind =
        rain === 'None' ? rain : 'Rain' in rain ? 'Rain' : 'Snow' in rain ? 'Snow' : 'Sandstorm'
    const intensity =
        rain === 'None'
            ? 0
            : 'Rain' in rain
              ? rain.Rain.intensity
              : 'Snow' in rain
                ? rain.Snow.intensity
                : rain.Sandstorm.intensity
    function precipitation(k: typeof kind, intensity: number) {
        const precipitation: Precipitation =
            k === 'None'
                ? k
                : k === 'Snow'
                  ? { Snow: { intensity } }
                  : k === 'Sandstorm'
                    ? { Sandstorm: { intensity } }
                    : { Rain: { intensity } }
        sky({ precipitation })
    }
    return (
        <>
            <div className="grid grid-cols-4 gap-1 mb-2">
                {weatherPresets.map((name) => (
                    <Button
                        key={name}
                        variant="outline"
                        size="xs"
                        aria-pressed={JSON.stringify(env) === JSON.stringify(weather[name])}
                        onClick={() => sky(weather[name])}
                    >
                        {t(name === 'Clear' ? 'Sunny' : name)}
                    </Button>
                ))}
            </div>
            <Numeric
                label={t('Sun elevation')}
                unit="°"
                min={-90}
                max={90}
                value={env.sun_elevation_deg}
                set={(sun_elevation_deg) => sky({ sun_elevation_deg })}
            />
            <Numeric
                label={t('Sun azimuth')}
                unit="°"
                max={360}
                value={env.sun_azimuth_deg}
                set={(sun_azimuth_deg) => sky({ sun_azimuth_deg })}
            />
            <Range
                label={t('Cloud cover')}
                value={env.cloud_cover}
                set={(cloud_cover) => sky({ cloud_cover })}
            />
            <Choice<typeof kind>
                label={t('Precipitation')}
                choices={['None', 'Rain', 'Snow', 'Sandstorm']}
                value={kind}
                display={(s) => t(s)}
                set={(s) => precipitation(s, intensity || 0.5)}
            />
            {kind !== 'None' && (
                <Range
                    label={t('Intensity')}
                    value={intensity}
                    set={(n) => precipitation(kind, n)}
                />
            )}
            <Range
                label={t('Wind')}
                value={env.wind_intensity}
                set={(wind_intensity) => sky({ wind_intensity })}
            />
            <Numeric
                label={t('Fog start')}
                unit="m"
                value={env.fog_start_m}
                set={(fog_start_m) => sky({ fog_start_m })}
            />
            <Range
                label={t('Puddles')}
                value={env.puddle_cover}
                set={(puddle_cover) => sky({ puddle_cover })}
            />
            <Range
                label={t('Snow cover')}
                value={env.snow_cover}
                set={(snow_cover) => sky({ snow_cover })}
            />
            <Numeric
                label={t('Visibility')}
                unit="m"
                min={1}
                value={env.fog_visibility_m}
                set={(fog_visibility_m) => sky({ fog_visibility_m })}
            />
            <Range
                label={t('Road wetness')}
                value={env.road_wetness}
                set={(road_wetness) => sky({ road_wetness })}
            />
        </>
    )
}
