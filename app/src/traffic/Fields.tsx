import { WeatherPresets } from '@/simulation/WeatherPresets'
import { flowKey } from './useTraffic'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { NumberInput } from '@/components/ui/number-input'
import { Button } from '@/components/ui/button'
import { HelpTip } from '@/components/ui/help-tip'
import { Slider } from '@/components/ui/slider'
import {
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue,
} from '@/components/ui/select'
import type {
    WalkingPolicy,
    TrafficPlan,
    TrafficModelPreset,
    EnvironmentState,
    PhasingScheme,
    JunctionTiming,
    Precipitation,
} from '@/generated'
import type { Editor } from './Workspace'

type Field<T> = { label: string; help?: string; value: T; set: (v: T) => void }
export function Numeric({
    label,
    help,
    value,
    set,
    min = 0,
    max = Number.MAX_SAFE_INTEGER,
    step = 1,
    unit,
    hint,
}: Field<number> & { unit?: string; min?: number; max?: number; step?: number; hint?: string }) {
    return (
        <label>
            <span className="inline-flex min-w-0 items-center gap-1">
                <span className="truncate">{label}</span>
                {help && <HelpTip label={help} />}
            </span>
            <span className="quantity">
                <NumberInput {...{ label, value, set, min, max, step }} />
                <small>{unit ?? (value === 0 ? hint : '')}</small>
            </span>
        </label>
    )
}
export function Choice<T extends string>({
    label,
    help,
    value,
    set,
    choices,
    display,
}: Field<T> & { choices: readonly T[]; display?: (v: T) => string }) {
    return (
        <div className="field">
            <span className="inline-flex min-w-0 items-center gap-1">
                <span className="truncate">{label}</span>
                {help && <HelpTip label={help} />}
            </span>
            <Select
                value={value}
                onValueChange={(v) => {
                    const item = choices.find((c) => c === v)
                    if (item) set(item)
                }}
            >
                <SelectTrigger
                    size="sm"
                    aria-label={label}
                    title={display ? display(value) : value}
                >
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
export function Range({ label, help, value, set, disabled }: Field<number> & { disabled?: boolean }) {
    const [draft, move] = useState<number>()
    const percent = draft ?? Math.round(value * 100)
    return (
        <div className="field">
            <span className="inline-flex min-w-0 items-center gap-1">
                <span className="truncate">{label}</span>
                {help && <HelpTip label={help} />}
            </span>
            <span className="flex items-center gap-1">
                <Slider
                    disabled={disabled}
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
    change: (v: Partial<JunctionTiming>) => void
}) {
    const { t } = useTranslation()
    const custom = v.phasing_scheme === 'Custom'
    const split = v.phasing_scheme === 'SplitApproach'
    const south = v.south_green_s ?? v.ns_green_s
    const west = v.west_green_s ?? v.ew_green_s
    const field = (
        key: Exclude<
            keyof JunctionTiming,
            'stages' | 'phase_order' | 'phasing_scheme' | 'right_turn_on_red' | 'countdown'
        >,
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
            value={v[key] ?? (key === 'south_green_s' ? south : west)}
            set={(n) => change({ [key]: n })}
        />
    )
    return (
        <>
            <h4>{t('Signal timing')}</h4>
            <Choice<PhasingScheme>
                label={t('Phasing')}
                value={v.phasing_scheme}
                set={(phasing_scheme) =>
                    phasing_scheme !== v.phasing_scheme &&
                    change({
                        phasing_scheme,
                        phase_order: null,
                        stages: [],
                        south_green_s: null,
                        west_green_s: null,
                    })
                }
                choices={
                    custom
                        ? ['Custom', 'TwoPhase', 'ProtectedLeft', 'SplitApproach']
                        : ['TwoPhase', 'ProtectedLeft', 'SplitApproach']
                }
                display={(s) => t(s)}
            />
            {field(
                'min_green_s',
                t('Minimum green'),
                4,
                Math.min(
                    v.ns_green_s,
                    v.ew_green_s,
                    south,
                    west,
                    ...v.stages.map((stage) => stage.green_s),
                ),
            )}
            {!custom &&
                field(
                    'ns_green_s',
                    t(split ? 'NorthApproachGreen' : 'N–S green'),
                    v.min_green_s,
                    90,
                )}
            {split && field('south_green_s', t('SouthApproachGreen'), v.min_green_s, 90)}
            {!custom &&
                field(
                    'ew_green_s',
                    t(split ? 'EastApproachGreen' : 'E–W green'),
                    v.min_green_s,
                    90,
                )}
            {split && field('west_green_s', t('WestApproachGreen'), v.min_green_s, 90)}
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
export function WalkingFields({
    policy,
    patch,
    note,
    hasPlaza,
}: {
    hasPlaza: boolean
    policy: WalkingPolicy
    patch: (value: Partial<WalkingPolicy>) => void
    note?: string
}) {
    const { t } = useTranslation()
    return (
        <>
            <h4>
                {t('Walking behavior')}
                {note && <HelpTip label={note} />}
            </h4>
            <Range
                label={t('Hurry on late green')}
                help={t('Hurry explanation')}
                value={policy.hurry_fraction}
                set={(hurry_fraction) => patch({ hurry_fraction })}
            />
            <Numeric
                label={t('Walking pace')}
                unit="m/s"
                min={0.6}
                max={1.9}
                step={0.025}
                value={policy.walk_speed_mps}
                set={(walk_speed_mps) => patch({ walk_speed_mps })}
            />
            <Numeric
                label={t('Running pace')}
                unit="m/s"
                min={2.1}
                max={5}
                step={0.05}
                value={policy.run_speed_mps}
                set={(run_speed_mps) => patch({ run_speed_mps })}
            />
            {hasPlaza && (
                <Numeric
                    label={t('Plaza pause limit')}
                    unit="s"
                    min={0}
                    max={60}
                    step={1}
                    value={policy.plaza_pause_s}
                    set={(plaza_pause_s) => patch({ plaza_pause_s })}
                />
            )}
        </>
    )
}

export function PlanFields({
    hasPlaza,
    plan: p,
    update,
    weather,
}: {
    hasPlaza: boolean
    plan: TrafficPlan
    update: Editor['update']
    weather: Record<string, EnvironmentState>
}) {
    const { t } = useTranslation()
    const [confirmFixed, askFixed] = useState(false)
    const adaptive = p.flows.some((f) => f.policy !== 'fixed')
    const duplicate =
        confirmFixed &&
        new Set(p.flows.map((f) => flowKey({ ...f, policy: 'fixed' }))).size !== p.flows.length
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
                max={1000}
                set={(cars) => patch({ cars })}
            />
            <Choice
                label={t('Fleet')}
                choices={['Passenger cars', 'Mixed urban traffic']}
                display={(s) => t(s)}
                value={p.urban_fleet ? 'Mixed urban traffic' : 'Passenger cars'}
                set={(s) => patch({ urban_fleet: s === 'Mixed urban traffic' })}
            />
            <Numeric
                label={t('Target pedestrians')}
                value={p.pedestrians ?? 0}
                max={300}
                set={(pedestrians) => patch({ pedestrians })}
            />
            {hasPlaza && (
                <Numeric
                    label={t('Additional plaza walkers')}
                    value={p.plaza_pedestrians}
                    max={120}
                    set={(plaza_pedestrians) => patch({ plaza_pedestrians })}
                />
            )}
            <Choice
                label={t('Spawn pattern')}
                choices={['Crossing entrances', 'Distributed sidewalks']}
                display={(s) => t(s)}
                value={p.ambient_pedestrians ? 'Distributed sidewalks' : 'Crossing entrances'}
                set={(s) => patch({ ambient_pedestrians: s === 'Distributed sidewalks' })}
            />
            <WalkingFields
                hasPlaza={hasPlaza}
                policy={p.walking_policy}
                patch={(change) =>
                    update((p) => ({ ...p, walking_policy: { ...p.walking_policy, ...change } }))
                }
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
                set={(model) => {
                    const confirm = model === 'CarlaTm' && adaptive
                    askFixed(confirm)
                    if (!confirm) patch({ model })
                }}
            />
            {confirmFixed && adaptive && (
                <div role="alert" className="space-y-2 border-l-2 border-primary bg-muted p-2">
                    <p>{t(duplicate ? 'Resolve duplicate flows' : 'Fixed routes required')}</p>
                    <div className="flex flex-wrap gap-1">
                        {!duplicate && (
                            <Button
                                size="xs"
                                onClick={() => {
                                    askFixed(false)
                                    update((current) => ({
                                        ...current,
                                        model: 'CarlaTm',
                                        flows: current.flows.map((f) => ({
                                            ...f,
                                            policy: 'fixed',
                                        })),
                                    }))
                                }}
                            >
                                {t('Convert routes')}
                            </Button>
                        )}
                        <Button size="xs" variant="outline" onClick={() => askFixed(false)}>
                            {t('Cancel')}
                        </Button>
                    </div>
                </div>
            )}
            <Range
                label={t('Heterogeneity')}
                disabled={d.classes.length > 0}
                value={d.heterogeneity}
                set={(heterogeneity) => driver({ heterogeneity })}
            />
            <fieldset disabled={p.model === 'CarlaTm'}>
                <Choice
                    label={t('Queue reaction')}
                    help={t('Queue explanation')}
                    choices={['Driver style', 'Fixed delay', 'No extra delay']}
                    display={(v) => t(v)}
                    value={
                        d.queue_reaction_s == null
                            ? 'Driver style'
                            : d.queue_reaction_s === 0
                              ? 'No extra delay'
                              : 'Fixed delay'
                    }
                    set={(v) =>
                        driver({
                            queue_reaction_s:
                                v === 'Driver style' ? null : v === 'No extra delay' ? 0 : 0.4,
                        })
                    }
                />
                {d.queue_reaction_s != null && d.queue_reaction_s > 0 && (
                    <Numeric
                        label={t('Reaction time')}
                        unit="s"
                        step={0.05}
                        min={0}
                        max={5}
                        value={d.queue_reaction_s}
                        set={(queue_reaction_s) => driver({ queue_reaction_s })}
                    />
                )}
            </fieldset>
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
type WeatherProps = {
    env: EnvironmentState
    weather: Record<string, EnvironmentState>
    sky: (change: Partial<EnvironmentState>) => void
}

export function WeatherFields({ env, weather, sky }: WeatherProps) {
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
            <div className="mb-2">
                <WeatherPresets env={env} weather={weather} apply={sky} />
            </div>
            <h4>{t('Sky and light')}</h4>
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
            <h4>{t('Precipitation and wind')}</h4>
            <Choice<typeof kind>
                label={t('Precipitation')}
                choices={['None', 'Rain', 'Snow', 'Sandstorm']}
                value={kind}
                display={(s) => t(s)}
                set={(s) => precipitation(s, intensity || 0.5)}
            />
            <Range
                disabled={kind === 'None'}
                label={t('Intensity')}
                value={intensity}
                set={(n) => precipitation(kind, n)}
            />
            <Range
                label={t('Wind')}
                value={env.wind_intensity}
                set={(wind_intensity) => sky({ wind_intensity })}
            />
            <h4>{t('Fog and visibility')}</h4>
            <Numeric
                label={t('Visibility')}
                min={1}
                unit="m"
                value={env.fog_visibility_m}
                set={(fog_visibility_m) =>
                    sky({
                        fog_visibility_m,
                        fog_start_m: Math.min(fog_visibility_m - 1, env.fog_start_m),
                    })
                }
            />
            <Numeric
                label={t('Fog start')}
                help={t('Fog explanation')}
                max={Math.max(0, env.fog_visibility_m - 1)}
                unit="m"
                value={env.fog_start_m}
                set={(fog_start_m) => sky({ fog_start_m })}
            />
            <div
                className="fog-profile"
                style={{
                    background: `linear-gradient(90deg, transparent ${(100 * env.fog_start_m) / env.fog_visibility_m}%, var(--muted-foreground))`,
                }}
            />
            <div className="mb-1 flex justify-between font-mono text-[10.5px] text-muted-foreground">
                <span>0 m</span>
                {env.fog_start_m > 0 && <span>{env.fog_start_m} m</span>}
                <span>{env.fog_visibility_m} m</span>
            </div>
            <h4>{t('Ground conditions')}</h4>
            <Range
                label={t('Road wetness')}
                value={env.road_wetness}
                set={(road_wetness) => sky({ road_wetness })}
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
                label={t('Road grip')}
                min={0.01}
                max={1}
                step={0.01}
                value={env.global_friction_scale}
                set={(global_friction_scale) => sky({ global_friction_scale })}
            />
            <Range
                label={t('Sand cover')}
                value={env.sand_cover}
                set={(sand_cover) => sky({ sand_cover })}
            />
        </>
    )
}
