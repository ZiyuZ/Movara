import { sameTrafficVersion } from '@/api/http'
import { useTranslation } from 'react-i18next'
import { MapPin, Trash2 } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Switch } from '@/components/ui/switch'
import type { PedestrianPace, PlannedWalk } from '@/generated'
import { Choice, Numeric } from './Fields'
import type { Editor } from './Workspace'

const paceLabels = { Auto: 'Auto', Walk: 'SidewalkWalk', Run: 'Running', Hold: 'Stay still' }

export function WalkFields({ editor: e }: { editor: Editor }) {
    const { t } = useTranslation()
    const { edit, change, choose, preview } = e.walk
    if (!edit || !e.plan || !e.state) return null
    const { original, draft, picking, version } = edit
    const { start, destination, schedule } = draft
    const stale = !sameTrafficVersion(version, e.state.version)
    const name = draft.name.trim()
    const duplicate =
        !name ||
        e.plan.population.walkers.some((w) => w.name !== original?.name && w.name.trim() === name)
    const error = stale
        ? t('Reopen to load changes')
        : duplicate
          ? t('Names must be unique')
          : start && destination && (preview.isError || preview.data?.reachable === false)
            ? t('No walking route')
            : ''
    function commit(walk?: PlannedWalk) {
        e.update(
            (p) => {
                const list = p.population.walkers
                const walkers =
                    original === undefined && walk
                        ? [...list, walk]
                        : list.flatMap((w) =>
                              w.name !== original?.name ? [w] : walk ? [walk] : [],
                          )
                return { ...p, population: { ...p.population, walkers } }
            },
            () => e.inspect(),
            version,
        )
    }
    return (
        <>
            <Input
                aria-label={t('Name')}
                value={draft.name}
                onChange={(ev) => change({ name: ev.target.value })}
            />
            <h4>{t('Route preview')}</h4>
            <p className="field-note">{t('Pick two sidewalks')}</p>
            {(['start', 'destination'] as const).map((key) => {
                const point = draft[key]
                const label = key === 'start' ? 'A' : 'B'
                return (
                    <Button
                        key={key}
                        variant={key === picking ? 'secondary' : 'outline'}
                        size="xs"
                        className="my-1 flex w-full justify-start"
                        aria-pressed={key === picking}
                        onClick={() => choose(key)}
                    >
                        <MapPin />
                        {label} ·{' '}
                        {point ? (
                            <span className="font-mono">
                                {point.x.toFixed(1)}, {point.y.toFixed(1)} m
                            </span>
                        ) : (
                            t(key === 'start' ? 'Pick start' : 'Pick destination')
                        )}
                    </Button>
                )
            })}
            <h4>{t('Behavior parameters')}</h4>
            <Choice<PedestrianPace | 'Custom speed'>
                label={t('Pedestrian pace')}
                value={draft.speed_mps == null ? draft.pace : 'Custom speed'}
                choices={
                    schedule
                        ? ['Auto', 'Walk', 'Run', 'Custom speed']
                        : ['Auto', 'Walk', 'Run', 'Hold', 'Custom speed']
                }
                display={(v) => t(v === 'Custom speed' ? v : paceLabels[v])}
                set={(v) =>
                    change(
                        v === 'Custom speed' ? { speed_mps: 1.35 } : { pace: v, speed_mps: null },
                    )
                }
            />
            {draft.speed_mps != null && (
                <Numeric
                    label={t('Speed')}
                    value={draft.speed_mps}
                    min={schedule ? 0.05 : 0}
                    max={12}
                    step={0.05}
                    unit="m/s"
                    set={(speed_mps) => change({ speed_mps })}
                />
            )}
            <div className="field">
                <span>{t('Recurring departures')}</span>
                <Switch
                    size="sm"
                    aria-label={t('Recurring departures')}
                    checked={!!schedule}
                    onCheckedChange={(enabled) =>
                        change(
                            enabled
                                ? {
                                      pace: draft.pace === 'Hold' ? 'Auto' : draft.pace,
                                      speed_mps: draft.speed_mps || null,
                                      schedule: { rate: 120, start_s: 0, count: null },
                                  }
                                : { schedule: null },
                        )
                    }
                />
            </div>
            {schedule && (
                <>
                    <Numeric
                        label={t('Pedestrians per hour')}
                        min={1}
                        max={4294967295}
                        value={schedule.rate}
                        unit="/h"
                        set={(rate) => change({ schedule: { ...schedule, rate } })}
                    />
                    <Numeric
                        label={t('Start time')}
                        max={4294967295}
                        value={schedule.start_s}
                        unit="s"
                        set={(start_s) => change({ schedule: { ...schedule, start_s } })}
                    />
                    <Numeric
                        label={t('Departure limit')}
                        max={4294967295}
                        value={schedule.count ?? 0}
                        hint="∞"
                        set={(n) => change({ schedule: { ...schedule, count: n || null } })}
                    />
                </>
            )}
            {error && (
                <p role="alert" className="text-destructive">
                    {error}
                </p>
            )}
            <div className="mt-3 flex items-center gap-1">
                {original != null && (
                    <Button
                        variant="ghost"
                        size="icon-xs"
                        aria-label={t('Remove item')}
                        disabled={stale || e.pending}
                        onClick={() => commit()}
                    >
                        <Trash2 />
                    </Button>
                )}
                <Button className="ml-auto" size="xs" variant="outline" onClick={() => e.inspect()}>
                    {t('Cancel')}
                </Button>
                <Button
                    size="xs"
                    disabled={
                        !!error || !start || !destination || !preview.data?.reachable || e.pending
                    }
                    onClick={() => start && commit({ ...draft, start, name })}
                >
                    {t('Apply')}
                </Button>
            </div>
        </>
    )
}
