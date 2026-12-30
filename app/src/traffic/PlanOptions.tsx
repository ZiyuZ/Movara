import { planTitle } from '@/i18n/planTitle'
import { Cycling } from './Cycling'
import { sameTrafficVersion } from '@/api/http'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { CloudSun, Plus, Trash2, Users } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogTitle } from '@/components/ui/dialog'
import { HelpTip } from '@/components/ui/help-tip'
import { Input } from '@/components/ui/input'
import { Switch } from '@/components/ui/switch'
import type { DriverClass, TrafficPlan, TrafficPlansState, WeatherPreset } from '@/generated'
import { Choice, Numeric, WeatherFields } from './Fields'
import type { Editor } from './Workspace'

type Panel = 'Driver mix' | 'Weather schedule'
type Props = { plan: TrafficPlan; state: TrafficPlansState; editor: Editor }

export function PlanOptions(props: Props) {
    const { t } = useTranslation()
    const [panel, open] = useState<Panel>()
    const { plan, editor } = props
    return (
        <div className="plan-options my-2 grid grid-cols-2 gap-1">
            <Button
                size="xs"
                variant="outline"
                disabled={editor.pending}
                onClick={() => open('Driver mix')}
            >
                <Users />
                {t('Driver mix')} · {plan.drivers.classes.length}
            </Button>
            <Button
                size="xs"
                variant="outline"
                disabled={editor.pending}
                onClick={() => open('Weather schedule')}
            >
                <CloudSun />
                {t('Weather schedule')} · {plan.presets.filter((p) => p.at_s != null).length}
            </Button>
            <Cycling {...props} />
            {panel && <PlanDialog {...props} panel={panel} close={() => open(undefined)} />}
        </div>
    )
}

function nextTime(items: WeatherPreset[]) {
    return (
        Math.ceil(
            items.reduce(
                (end, p) => (p.at_s == null ? end : Math.max(end, p.at_s + p.duration_s)),
                0,
            ),
        ) + 60
    )
}
function PlanDialog({
    plan,
    state,
    editor,
    panel,
    close,
}: Props & { panel: Panel; close: () => void }) {
    const { t } = useTranslation()
    const drivers = panel === 'Driver mix'
    const [version] = useState(state.version)
    const [classes, setClasses] = useState(plan.drivers.classes)
    const [cues, setCues] = useState(plan.presets)
    const [index, select] = useState(0)
    const list = drivers ? classes : cues
    const current = list[index]
    const total = classes.reduce((sum, c) => sum + c.share, 0)
    const names = list.map((c) => c.name.trim())
    const starts = cues.flatMap((p) => (p.at_s == null ? [] : [Math.round(p.at_s * 50)]))
    const stale = !sameTrafficVersion(version, state.version)
    const error = stale
        ? t('Reopen to load changes')
        : names.some((n) => !n) || new Set(names).size !== names.length
          ? t('Names must be unique')
          : drivers && classes.length && Math.abs(total - 1) > 1e-7
            ? t('Driver shares must total 100%')
            : !drivers && new Set(starts).size !== starts.length
              ? t('Choose a unique positive weather trigger time')
              : ''
    function add() {
        const base = drivers ? t('Class') : t('Weather')
        let i = 1
        while (names.includes(base + ' ' + i)) i++
        const name = base + ' ' + i
        if (drivers) {
            const share = classes.length ? 0 : 1
            setClasses([
                ...classes,
                {
                    name,
                    share,
                    style: 'Standard',
                    speed_scale: 1,
                    headway_scale: 1,
                    accel_scale: 1,
                    reaction_delay_s: 0,
                    variation: 0,
                },
            ])
        } else {
            setCues([
                ...cues,
                { name, at_s: nextTime(cues), duration_s: 5, environment: plan.environment },
            ])
        }
        select(list.length)
    }
    function remove() {
        if (drivers) setClasses(classes.filter((_, i) => i !== index))
        else setCues(cues.filter((_, i) => i !== index))
        select(Math.max(0, index - 1))
    }
    const driver = (patch: Partial<DriverClass>) =>
        setClasses((prev) => prev.map((c, i) => (i === index ? { ...c, ...patch } : c)))
    const weather = (patch: Partial<WeatherPreset>) =>
        setCues((prev) => prev.map((c, i) => (i === index ? { ...c, ...patch } : c)))
    const cue = cues[index]
    function apply() {
        editor.update(
            (p) =>
                drivers ? { ...p, drivers: { ...p.drivers, classes } } : { ...p, presets: cues },
            close,
            version,
        )
    }
    return (
        <Dialog
            open
            onOpenChange={(open) => {
                if (!open) close()
            }}
        >
            <DialogContent
                aria-describedby={undefined}
                className="gap-0 overflow-hidden rounded-md p-0 sm:max-w-[570px]"
            >
                <DialogTitle className="flex items-center gap-1.5 truncate border-b px-4 py-3 pr-10 text-sm">
                    <span>{t(panel)}</span>
                    <span className="truncate font-normal text-muted-foreground">
                        / {planTitle(plan.name)}
                    </span>
                    <HelpTip
                        label={t(drivers ? 'Class sampling note' : 'Weather schedule note')}
                        side="bottom"
                    />
                </DialogTitle>
                <div className="grid h-[min(390px,60vh)] grid-cols-[36%_1fr] text-xs">
                    <div className="flex min-h-0 flex-col border-r bg-muted/25">
                        <div className="flex items-center justify-between gap-1 border-b p-2">
                            <Button size="xs" variant="ghost" onClick={add}>
                                <Plus />
                                {t(drivers ? 'Add class' : 'Add weather')}
                            </Button>
                            <Button
                                size="icon-xs"
                                variant="ghost"
                                aria-label={t('Remove item')}
                                disabled={!current}
                                onClick={remove}
                            >
                                <Trash2 />
                            </Button>
                        </div>
                        <div className="flex-1 overflow-auto p-1">
                            {list.map((c, i) => (
                                <Button
                                    variant="ghost"
                                    size="xs"
                                    key={i}
                                    aria-pressed={i === index}
                                    className="w-full justify-between px-2 aria-pressed:bg-accent aria-pressed:text-primary"
                                    onClick={() => select(i)}
                                >
                                    <span className="truncate">{c.name || '—'}</span>
                                    <span className="font-mono text-[11px]">
                                        {'share' in c
                                            ? Number((c.share * 100).toFixed(2)) + '%'
                                            : c.at_s == null
                                              ? '—'
                                              : c.at_s + ' s'}
                                    </span>
                                </Button>
                            ))}
                        </div>
                        {drivers && classes.length > 0 && (
                            <div className="border-t p-2 flex justify-between">
                                <Button
                                    size="xs"
                                    variant="outline"
                                    onClick={() =>
                                        setClasses(
                                            classes.map((c) => ({
                                                ...c,
                                                share: 1 / classes.length,
                                            })),
                                        )
                                    }
                                >
                                    {t('Split equally')}
                                </Button>
                                <span className="font-mono self-center">
                                    {Number((total * 100).toFixed(3))}%
                                </span>
                            </div>
                        )}
                    </div>
                    <div key={index} className="traffic-fields min-w-0 overflow-auto">
                        {current && (
                            <>
                                <label>
                                    {t('Name')}
                                    <Input
                                        value={current.name}
                                        onChange={(ev) =>
                                            (drivers ? driver : weather)({ name: ev.target.value })
                                        }
                                    />
                                </label>
                                {drivers ? (
                                    <DriverFields item={classes[index]} patch={driver} />
                                ) : (
                                    <>
                                        <div className="field">
                                            <span>{t('Timed trigger')}</span>
                                            <Switch
                                                size="sm"
                                                aria-label={t('Timed trigger')}
                                                checked={cue.at_s != null}
                                                onCheckedChange={(yes) =>
                                                    weather({ at_s: yes ? nextTime(cues) : null })
                                                }
                                            />
                                        </div>
                                        {cue.at_s != null && (
                                            <Numeric
                                                label={t('AtTime')}
                                                min={0.02}
                                                step={0.02}
                                                unit="s"
                                                value={cue.at_s}
                                                set={(at_s) => weather({ at_s })}
                                            />
                                        )}
                                        <Numeric
                                            label={t('Transition time')}
                                            step={0.1}
                                            unit="s"
                                            value={cue.duration_s}
                                            set={(duration_s) => weather({ duration_s })}
                                        />
                                        <h4>{t('Weather presets')}</h4>
                                        <WeatherFields
                                            env={cue.environment}
                                            weather={state.weather}
                                            sky={(patch) =>
                                                weather({
                                                    environment: { ...cue.environment, ...patch },
                                                })
                                            }
                                        />
                                    </>
                                )}
                            </>
                        )}
                    </div>
                </div>
                <div className="flex items-center justify-end gap-2 border-t p-3">
                    {error && (
                        <span role="alert" className="mr-auto text-xs text-destructive">
                            {error}
                        </span>
                    )}
                    <Button variant="outline" size="xs" onClick={close}>
                        {t('Cancel')}
                    </Button>
                    <Button size="xs" disabled={!!error || editor.pending} onClick={apply}>
                        {t('Apply')}
                    </Button>
                </div>
            </DialogContent>
        </Dialog>
    )
}

function DriverFields({
    item,
    patch,
}: {
    item: DriverClass
    patch: (change: Partial<DriverClass>) => void
}) {
    const { t } = useTranslation()
    return (
        <>
            <Numeric
                label={t('Share')}
                value={Number((item.share * 100).toFixed(6))}
                unit="%"
                max={100}
                step={0.1}
                set={(n) => patch({ share: n / 100 })}
            />
            <Choice<DriverClass['style']>
                label={t('Driving style')}
                choices={['Standard', 'Cautious', 'Aggressive', 'SlowReaction']}
                display={(s) => t(s)}
                value={item.style}
                set={(style) => patch({ style })}
            />
            <h4>{t('Behavior parameters')}</h4>
            <Numeric
                label={t('Speed factor')}
                min={0.1}
                max={4}
                step={0.01}
                value={item.speed_scale}
                set={(speed_scale) => patch({ speed_scale })}
            />
            <Numeric
                label={t('Headway factor')}
                min={0.1}
                max={4}
                step={0.01}
                value={item.headway_scale}
                set={(headway_scale) => patch({ headway_scale })}
            />
            <Numeric
                label={t('Acceleration factor')}
                min={0.1}
                max={4}
                step={0.01}
                value={item.accel_scale}
                set={(accel_scale) => patch({ accel_scale })}
            />
            <Numeric
                label={t('Reaction delay')}
                unit="s"
                max={3}
                step={0.05}
                value={item.reaction_delay_s}
                set={(reaction_delay_s) => patch({ reaction_delay_s })}
            />
            <Numeric
                label={t('Within-class variation')}
                unit="%"
                max={90}
                value={Number((item.variation * 100).toFixed(4))}
                set={(n) => patch({ variation: n / 100 })}
            />
        </>
    )
}
