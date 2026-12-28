import { useLayoutEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Copy, Trash2 } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { HelpTip } from '@/components/ui/help-tip'
import { Input } from '@/components/ui/input'
import type { Frame, ScenarioEvent, Command } from '@/generated'
import { Choice, Numeric } from '@/traffic/Fields'
import { ActionFields } from './ActionFields'
import { TriggerFields } from './TriggerFields'
import { usePlacement, type Picking } from './placement'
import { type Context, leaves, dependents, unique } from './model'
import './events.css'

export type Draft = { event: ScenarioEvent; original?: ScenarioEvent }
type Props = {
    ctx: Context
    events: ScenarioEvent[]
    draft: Draft
    change: (next: Draft) => void
    frame?: Frame
    busy: boolean
    stale?: boolean
    cancel: () => void
    apply: (e: ScenarioEvent) => void
    remove?: () => void
    execute?: (command: Command) => void
}
export function EventEditor({
    ctx,
    events,
    draft,
    change,
    frame,
    busy,
    stale,
    cancel,
    apply,
    remove,
    execute,
}: Props) {
    const { t } = useTranslation()
    const { event, original } = draft
    const [picking, setPicking] = useState<Picking>()
    const name = event.id.trim()
    const hazard = 'SpawnHazard' in event.action ? event.action.SpawnHazard : null
    const blocked = dependents(events, original?.id)
    const previous = ctx.ids.filter((id) => !blocked.has(id))
    const repeated = event.max_fires !== undefined && event.max_fires !== 1
    const missingJunction = leaves(event.trigger).some(
        (v) => 'SignalStateIs' in v && !ctx.junctions.has(v.SignalStateIs.junction_id),
    )
    const error = stale
        ? t('Reopen to load changes')
        : !name
          ? t('Enter event name')
          : name !== original?.id && ctx.ids.includes(name)
            ? t('Event ID in use')
            : /^weather-\d+$/.test(name)
              ? t('Weather cue IDs are reserved')
              : missingJunction ||
                  ('SignalOverride' in event.action &&
                      !ctx.junctions.has(event.action.SignalOverride.junction_id))
                ? t('No controlled junctions')
                : repeated && event.edge === 'Level' && !event.cooldown_s
                  ? t('Set a repeat interval')
                  : ''
    function patch(v: Partial<ScenarioEvent>) {
        setPicking(undefined)
        change({ ...draft, event: { ...event, ...v } })
    }
    function toggle(k: Picking) {
        setPicking((p) =>
            p === k || (typeof p === 'object' && typeof k === 'object' && p.trigger === k.trigger)
                ? undefined
                : k,
        )
    }
    useLayoutEffect(() => {
        usePlacement.setState({
            event,
            dirty: event !== original,
            picking,
            place: (point) => {
                const a = event.action
                const round = (v: number) => Math.round(v * 100) / 100
                const center = { x: round(point.x), y: round(point.y) }
                if (picking === 'hazard' && 'SpawnHazard' in a && a.SpawnHazard.pose)
                    patch({
                        action: {
                            SpawnHazard: {
                                ...a.SpawnHazard,
                                pose: {
                                    ...a.SpawnHazard.pose,
                                    position: { ...center, z: round(point.z) },
                                },
                            },
                        },
                    })
                if (typeof picking === 'object') picking.place(center)
            },
        })
        function escape(e: KeyboardEvent) {
            if (e.key === 'Escape') setPicking(undefined)
        }
        if (picking) window.addEventListener('keydown', escape)
        return () => {
            window.removeEventListener('keydown', escape)
            usePlacement.setState({}, true)
        }
    }, [event, original, picking])
    return (
        <div className="event-editor">
            <div className="flex gap-1">
                <Input
                    aria-label={t('Event ID')}
                    placeholder={t('Event ID')}
                    value={event.id}
                    onChange={(ev) => patch({ id: ev.target.value })}
                />
                {original && (
                    <Button
                        variant="ghost"
                        size="icon-xs"
                        aria-label={t('Duplicate event')}
                        title={t('Duplicate event')}
                        onClick={() => change({ event: { ...event, id: unique(name, ctx.ids) } })}
                    >
                        <Copy />
                    </Button>
                )}
            </div>
            <TriggerFields
                ctx={ctx}
                previous={previous}
                value={event.trigger}
                set={(trigger) => patch({ trigger })}
                picking={picking}
                pick={toggle}
            />
            <ActionFields
                ctx={ctx}
                event={event}
                patch={patch}
                frame={frame}
                picking={picking === 'hazard'}
                pick={() => toggle('hazard')}
            />
            {hazard && execute && (
                <Button
                    size="xs"
                    variant="outline"
                    className="mt-1 w-full"
                    disabled={busy || (!hazard.pose && frame?.ego_entity_id == null)}
                    onClick={() =>
                        execute(
                            hazard.pose
                                ? {
                                      SpawnHazard: {
                                          kind: hazard.kind,
                                          position: hazard.pose.position,
                                          yaw: hazard.pose.yaw,
                                      },
                                  }
                                : {
                                      SpawnHazardAheadOfEgo: {
                                          kind: hazard.kind,
                                          distance_m: hazard.ahead_distance_m ?? 18,
                                      },
                                  },
                        )
                    }
                >
                    {t('Place now')}
                </Button>
            )}
            <h4>
                {t('Repetition')}
                <HelpTip label={t('Repeat note')} />
            </h4>
            <Numeric
                label={t('Fire limit')}
                min={0}
                max={4294967295}
                hint="∞"
                value={event.max_fires === undefined ? 1 : (event.max_fires ?? 0)}
                set={(n) =>
                    patch({
                        max_fires: n || null,
                        edge: n === 1 ? 'Rising' : (event.edge ?? 'Rising'),
                        cooldown_s: n === 1 ? 0 : event.cooldown_s || 5,
                    })
                }
            />
            {repeated && (
                <>
                    <Choice
                        label={t('Evaluation')}
                        value={event.edge ?? 'Rising'}
                        choices={['Rising', 'Level'] as const}
                        set={(edge) => patch({ edge })}
                        display={(v) => t(v)}
                    />
                    <Numeric
                        label={t('Cooldown')}
                        unit="s"
                        step={0.1}
                        min={event.edge === 'Level' ? 0.1 : 0}
                        value={event.cooldown_s ?? 0}
                        set={(cooldown_s) => patch({ cooldown_s })}
                    />
                </>
            )}
            {blocked.size > 1 && (
                <div className="field-note">
                    {t('Dependent events')} · {Array.from(blocked).slice(1).join(', ')}
                </div>
            )}
            <div className="event-commit">
                {error && <p role="alert">{error}</p>}
                <div className="flex gap-1">
                    {original && remove && (
                        <Button
                            disabled={busy || stale || blocked.size > 1}
                            aria-label={t('Delete event')}
                            title={t('Delete event')}
                            size="icon-xs"
                            variant="ghost"
                            onClick={remove}
                        >
                            <Trash2 />
                        </Button>
                    )}
                    <Button
                        className="ml-auto"
                        variant="outline"
                        size="xs"
                        disabled={busy}
                        onClick={cancel}
                    >
                        {t('Cancel')}
                    </Button>
                    <Button
                        size="xs"
                        disabled={!!error || busy}
                        onClick={() => apply({ ...event, id: name })}
                    >
                        {t(frame ? 'Register event' : 'Apply')}
                    </Button>
                </div>
            </div>
        </div>
    )
}
