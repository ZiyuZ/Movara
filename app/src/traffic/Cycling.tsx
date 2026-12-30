import { planTitle } from '@/i18n/planTitle'
import { shallow } from 'zustand/shallow'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Bike } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogTitle } from '@/components/ui/dialog'
import { HelpTip } from '@/components/ui/help-tip'
import { Switch } from '@/components/ui/switch'
import type { CyclingPolicy, TrafficPlan, TrafficPlansState } from '@/generated'
import { sameTrafficVersion } from '@/api/http'
import { Numeric, Range } from './Fields'
import type { Editor } from './Workspace'

const presets = (city: CyclingPolicy): Record<string, CyclingPolicy> => ({
    'Single file': {
        shared: 0.2,
        electric: 0.3,
        delivery: 0.05,
        speed_scale: 1,
        variation: 0.2,
        gap_scale: 1.25,
        lateral_freedom: 0,
        overtaking: 0,
        filtering: 0,
        companionship: 0,
        borrowing: 0,
        sidewalk: 0,
        sidewalk_reverse: 0,
        red_gap_fraction: 0,
    },
    'City traffic': city,
    'Peak traffic': {
        shared: 0.18,
        electric: 0.5,
        delivery: 0.21,
        speed_scale: 1.05,
        variation: 0.86,
        gap_scale: 0.76,
        lateral_freedom: 1,
        overtaking: 0.94,
        filtering: 0.95,
        companionship: 0.38,
        borrowing: 0.84,
        sidewalk: 0.12,
        sidewalk_reverse: 0,
        red_gap_fraction: 0,
    },
})

type Props = { editor: Editor; plan: TrafficPlan; state: TrafficPlansState }
export function Cycling(props: Props) {
    const { t } = useTranslation()
    const [open, set] = useState(false)
    return (
        <>
            <Button
                size="xs"
                variant="outline"
                disabled={props.editor.pending}
                className="col-span-2"
                onClick={() => set(true)}
            >
                <Bike />
                {t('Cycling behavior')} · {props.plan.cyclists ?? t('Automatic')}
            </Button>
            {open && <Settings {...props} close={() => set(false)} />}
        </>
    )
}
function Settings({ editor, plan, state, close }: Props & { close: () => void }) {
    const { t } = useTranslation()
    const [version] = useState(state.version)
    const [p, set] = useState(plan.cycling_policy)
    const [automatic, setAutomatic] = useState(plan.cyclists === null)
    const [count, change] = useState(plan.cyclists ?? 36)
    const stale = !sameTrafficVersion(version, state.version)
    const rest = Math.round((1 - p.shared - p.electric - p.delivery) * 100)
    const adjust = (k: keyof CyclingPolicy, value: number) => set((v) => ({ ...v, [k]: value }))
    const rate = (key: keyof CyclingPolicy, label: string, disabled = false) => (
        <Range label={t(label)} value={p[key]} disabled={disabled} set={(v) => adjust(key, v)} />
    )
    return (
        <Dialog
            open
            onOpenChange={(o) => {
                if (!o) close()
            }}
        >
            <DialogContent
                aria-describedby={undefined}
                className="gap-0 overflow-hidden rounded-md p-0 sm:max-w-[650px]"
            >
                <DialogTitle className="flex items-center gap-1.5 truncate border-b px-4 py-3 pr-10 text-sm">
                    <span>{t('Cycling behavior')}</span>
                    <span className="truncate font-normal text-muted-foreground">
                        / {planTitle(plan.name)}
                    </span>
                    <HelpTip
                        label={t('Rider presets change behavior only. Counts depend on usable space.')}
                        side="bottom"
                    />
                </DialogTitle>
                <div className="traffic-fields max-h-[72vh] overflow-auto">
                    <div className="grid grid-cols-3 gap-1 pb-2">
                        {Object.entries(presets(state.template.cycling_policy)).map(
                            ([label, next]) => (
                                <Button
                                    key={label}
                                    variant="outline"
                                    size="xs"
                                    aria-pressed={shallow(next, p)}
                                    onClick={() => set(next)}
                                >
                                    {t(label)}
                                </Button>
                            ),
                        )}
                    </div>
                    <div className="grid sm:grid-cols-2 sm:divide-x">
                        <section className="sm:pr-4">
                            <h4>{t('Population')}</h4>
                            <div className="field">
                                <span>{t('Automatic')}</span>
                                <Switch
                                    aria-label={t('Automatic')}
                                    checked={automatic}
                                    onCheckedChange={setAutomatic}
                                />
                            </div>
                            <fieldset disabled={automatic} className="disabled:opacity-50">
                                <Numeric
                                    label={t('Cyclist target')}
                                    max={300}
                                    value={count}
                                    set={change}
                                    hint={automatic ? t('Automatic') : undefined}
                                />
                            </fieldset>
                            <h4>{t('Rider mix')}</h4>
                            {rate('shared', 'SharedBike')}
                            {rate('electric', 'ElectricBike')}
                            {rate('delivery', 'DeliveryBike')}
                            <div className="field">
                                <span className="inline-flex items-center gap-1">
                                    {t('Bicycle')}
                                    <HelpTip label={t('The remaining share uses private bicycles.')} />
                                </span>
                                <code
                                    className={
                                        rest < 0 ? 'text-right text-destructive' : 'text-right'
                                    }
                                >
                                    {rest}%
                                </code>
                            </div>
                            {rate('sidewalk', 'Sidewalk riding')}
                            <h4>
                                {t('Riding with others')}
                                <HelpTip
                                    label={t(
                                        'Riders pair on wide cycleways. On shared roads they can cross a broken line to pass a queue.',
                                    )}
                                />
                            </h4>
                            {rate('companionship', 'Ride in pairs', !p.lateral_freedom)}
                            {rate('borrowing', 'Share adjacent lane', !p.lateral_freedom)}
                        </section>
                        <section className="sm:pl-4">
                            <h4>{t('Cycling behavior')}</h4>
                            <Numeric
                                label={t('Speed factor')}
                                value={p.speed_scale}
                                min={0.6}
                                max={1.4}
                                step={0.05}
                                unit="×"
                                set={(v) => adjust('speed_scale', v)}
                            />
                            <Numeric
                                label={t('Gap factor')}
                                value={p.gap_scale}
                                min={0.6}
                                max={1.8}
                                step={0.05}
                                unit="×"
                                set={(v) => adjust('gap_scale', v)}
                            />
                            {rate('variation', 'Individual variation')}
                            {rate('lateral_freedom', 'Lateral freedom')}
                            {rate('overtaking', 'Overtaking', !p.lateral_freedom)}
                            {rate('filtering', 'Queue filtering', !p.lateral_freedom)}
                            <h4>
                                {t('Experimental behavior')}
                                <HelpTip
                                    label={t(
                                        'Sidewalk direction applies at spawn. Riders accepting a red gap still check traffic and pedestrians.',
                                    )}
                                />
                            </h4>
                            {rate('sidewalk_reverse', 'Reverse sidewalk starts', !p.sidewalk)}
                            {rate('red_gap_fraction', 'Accept gaps on red')}
                        </section>
                    </div>
                </div>
                <div className="flex items-center justify-end gap-2 border-t px-4 py-2">
                    <span className="mr-auto text-destructive text-xs">
                        {stale
                            ? t('Reopen to load changes')
                            : rest < 0
                              ? t('Check cycling probabilities and vehicle mix')
                              : null}
                    </span>
                    <Button variant="ghost" size="xs" onClick={close}>
                        {t('Cancel')}
                    </Button>
                    <Button
                        size="xs"
                        disabled={stale || rest < 0 || editor.pending}
                        onClick={() =>
                            editor.update(
                                (v) => ({
                                    ...v,
                                    cyclists: automatic ? null : count,
                                    cycling_policy: p,
                                }),
                                close,
                                version,
                            )
                        }
                    >
                        {t('Apply')}
                    </Button>
                </div>
            </DialogContent>
        </Dialog>
    )
}
