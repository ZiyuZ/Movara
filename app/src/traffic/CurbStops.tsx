import { useTranslation } from 'react-i18next'
import { Trash2 } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { HelpTip } from '@/components/ui/help-tip'
import { navigate } from '@/store/camera'
import type { PlacedVehicle } from '@/generated'
import { Numeric } from './Fields'
import { sameLane } from './signalPreview'
import type { Editor } from './Workspace'

export function CurbStops({ editor: e }: { editor: Editor }) {
    const { t } = useTranslation()
    const sites = e.state?.curb_sites ?? []
    const cars = e.plan?.population.vehicles ?? []
    if (!sites.length && !cars.some((c) => c.curb_stop)) return null
    function change(edit: (cars: PlacedVehicle[]) => PlacedVehicle[]) {
        e.update((p) => ({
            ...p,
            population: { ...p.population, vehicles: edit(p.population.vehicles) },
        }))
    }
    return (
        <details className="my-2">
            <summary className="cursor-pointer">
                <span className="inline-flex items-center gap-1">
                    {t('Curb stops')} · {cars.filter((c) => c.curb_stop).length}
                    <HelpTip label={t('Curb rules')} />
                </span>
            </summary>
            <fieldset disabled={e.pending}>
                {sites.map(({ start, rule }, i) => {
                    const busy = cars.some(
                        (c) =>
                            sameLane(c.start.key, start.key) &&
                            Math.hypot(c.start.x - start.x, c.start.y - start.y) < 4,
                    )
                    return (
                        <div className="flex items-center justify-between my-1" key={i}>
                            <Button
                                size="xs"
                                variant="ghost"
                                onClick={() =>
                                    navigate('focus', { x: start.x, y: start.y, z: 0 }, 42)
                                }
                            >
                                R{start.key.road_id} · {t(rule.kind)}
                            </Button>
                            {rule.kind !== 'no_stopping' && (
                                <Button
                                    variant="outline"
                                    size="xs"
                                    disabled={busy}
                                    onClick={() =>
                                        change((list) => {
                                            let k = i + 1
                                            while (list.some((c) => c.name === 'C' + k)) k++
                                            return [
                                                ...list,
                                                {
                                                    name: 'C' + k,
                                                    start,
                                                    exit: null,
                                                    speed_mps: 0,
                                                    curb_stop: {
                                                        seconds: 30,
                                                        loading: rule.kind === 'no_parking',
                                                    },
                                                },
                                            ]
                                        })
                                    }
                                >
                                    {t(rule.kind === 'no_parking' ? 'Load only' : 'Park vehicle')}
                                </Button>
                            )}
                        </div>
                    )
                })}
                {cars.map(
                    (c) =>
                        c.curb_stop && (
                            <div key={c.name} className="flex items-center gap-1">
                                <Numeric
                                    label={
                                        c.name +
                                        ' · ' +
                                        t(c.curb_stop.loading ? 'Load only' : 'Park vehicle')
                                    }
                                    value={c.curb_stop.seconds}
                                    min={1}
                                    max={86400}
                                    unit="s"
                                    set={(seconds) =>
                                        change((list) =>
                                            list.map((v) =>
                                                v.name === c.name && v.curb_stop
                                                    ? {
                                                          ...v,
                                                          curb_stop: { ...v.curb_stop, seconds },
                                                      }
                                                    : v,
                                            ),
                                        )
                                    }
                                />
                                <Button
                                    variant="ghost"
                                    aria-label={t('Delete')}
                                    size="xs"
                                    onClick={() =>
                                        change((list) => list.filter((v) => v.name !== c.name))
                                    }
                                >
                                    <Trash2 />
                                </Button>
                            </div>
                        ),
                )}
            </fieldset>
        </details>
    )
}
