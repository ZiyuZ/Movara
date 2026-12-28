import { useLayoutEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Plus, Workflow, ChevronDown, ChevronUp } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Section } from '@/shell/PanelTools'
import { Hint } from '@/shell/Actions'
import type { WorkspaceData } from '@/shell/useWorkspace'
import type { ScenarioEvent } from '@/generated'
import { sameTrafficVersion } from '@/api/http'
import { EventEditor } from './EventEditor'
import { condition, due, effect, newEvent, rename, unique } from './model'

type Props = { data: WorkspaceData; filter?: string }
export function PlanEvents({ data, filter = '' }: Props) {
    const { t } = useTranslation()
    const { plan, event, openEvent, pending } = data.traffic
    if (!plan) return null
    const list = filter
        ? plan.events.filter(
              (v) =>
                  v.id.toLowerCase().includes(filter) ||
                  t(effect(v.action)).toLowerCase().includes(filter),
          )
        : plan.events
    return (
        <Section
            label={t('Experiment events')}
            count={list.length}
            actions={
                <Hint label={t('New event')}>
                    <Button
                        size="icon-xs"
                        variant="ghost"
                        aria-label={t('New event')}
                        disabled={pending}
                        onClick={() =>
                            openEvent(
                                newEvent(
                                    unique(
                                        t('Event'),
                                        plan.events.map((v) => v.id),
                                    ),
                                    { AtTime: { time_s: 10 } },
                                ),
                                true,
                            )
                        }
                    >
                        <Plus />
                    </Button>
                </Hint>
            }
        >
            {!list.length && (
                <div className="empty">{t(filter ? 'No matches' : 'Plan events note')}</div>
            )}
            {list.map((v, i) => (
                <Button
                    className="tree"
                    key={v.id}
                    variant="ghost"
                    size="xs"
                    data-tour={i === 0 ? 'event' : undefined}
                    aria-pressed={event?.original?.id === v.id}
                    onClick={() => openEvent(v)}
                >
                    <Workflow />
                    <span className="truncate">{v.id}</span>
                    <span className="ml-auto font-mono text-[10px]">
                        {due(v.trigger) != null ? due(v.trigger) + ' s' : t(effect(v.action))}
                    </span>
                </Button>
            ))}
        </Section>
    )
}
export function PlanEventEditor({ data }: Props) {
    const e = data.traffic
    const { event, state, plan } = e
    if (!event || !state || !plan) return null
    const view = data.network.data
    const origin = view
        ? {
              x: (view.bounds_min.x + view.bounds_max.x) / 2,
              y: (view.bounds_min.y + view.bounds_max.y) / 2,
              z: 0,
          }
        : { x: 0, y: 0, z: 0 }
    function commit(before: NonNullable<typeof event>, next?: ScenarioEvent) {
        const from = before.original?.id
        e.update(
            (p) => {
                const events = p.events.flatMap((item) => {
                    if (item.id === from) return next ? [next] : []
                    if (from && next && from !== next.id)
                        return [{ ...item, trigger: rename(item.trigger, from, next.id) }]
                    return [item]
                })
                if (!from && next) events.push(next)
                return { ...p, events }
            },
            () => e.inspect(),
            before.version,
        )
    }
    return (
        <EventEditor
            key={event.original?.id ?? ''}
            draft={event}
            events={plan.events}
            busy={e.pending}
            stale={!sameTrafficVersion(event.version, state.version)}
            ctx={{
                surfaces: data.network.data?.road_surfaces,
                now: 0,
                weather: state.weather,
                origin,
                ids: plan.events.map((v) => v.id),
                junctions: new Map(
                    Object.entries(state.timings).map(([id, value]) => [
                        Number(id),
                        (plan.timings[id] ?? value).phasing_scheme,
                    ]),
                ),
            }}
            change={(v) => e.editEvent({ ...v, version: event.version })}
            cancel={() => e.inspect()}
            apply={(v) => commit(event, v)}
            remove={() => commit(event)}
        />
    )
}

function duration(e: ScenarioEvent) {
    const a = e.action
    if ('WeatherTransition' in a) return a.WeatherTransition.transition_s
    if ('SignalOverride' in a) return a.SignalOverride.duration_s ?? 0
    return 0
}
export function Timeline({ data }: Props) {
    const { t } = useTranslation()
    const { plan, event, editEvent, openEvent, flow, walk, junction, eventDirty } = data.traffic
    const [collapsed, collapse] = useState(false)
    const [drag, setDrag] = useState<{ x: number; width: number; end: number }>()
    const selectedRow = useRef<HTMLDivElement>(null)
    useLayoutEffect(() => {
        selectedRow.current?.scrollIntoView({ block: 'nearest' })
    }, [event?.original, !!event, collapsed])
    if (!plan || flow || walk.edit || junction != null) return null
    const items = plan.events.map((v) => (event?.original?.id === v.id ? event.event : v))
    if (event && !event.original) items.push(event.event)
    if (!items.length) return null
    const end =
        drag?.end ??
        Math.max(
            30,
            Math.ceil(
                items.reduce((n, v) => Math.max(n, (due(v.trigger) ?? 0) + duration(v)), 0) / 30,
            ) * 30,
        )
    return (
        <div className="event-strip">
            <header>
                <Button
                    variant="ghost"
                    size="icon-xs"
                    aria-label={t('Event timeline')}
                    aria-expanded={!collapsed}
                    onClick={() => collapse(!collapsed)}
                >
                    {collapsed ? <ChevronUp /> : <ChevronDown />}
                </Button>
                <strong>{t('Event timeline')}</strong>
                <span className="truncate text-muted-foreground">
                    {event && due(event.event.trigger) == null
                        ? t(condition(event.event.trigger) ?? 'Imported condition')
                        : t(event ? 'Drag event time' : 'Select to edit')}
                </span>
                <small className="ml-auto font-mono">0 – {end} s</small>
            </header>
            {!collapsed && (
                <div className="event-tracks">
                    <div className="event-track">
                        <span />
                        <div className="ruler">
                            {Array.from({ length: 6 }, (_, i) => (
                                <small key={i}>{(i * end) / 5}</small>
                            ))}
                        </div>
                    </div>
                    {items.map((v, i) => {
                        const selected = v === event?.event
                        const time = due(v.trigger)
                        const tr = v.trigger
                        const choose = () => {
                            if (!selected && !eventDirty) openEvent(v)
                        }
                        const set = (s: number) => {
                            if (!event || !selected || tr === 'Manual') return
                            const n = Math.round(Math.max(0, Math.min(end, s)) * 10) / 10
                            editEvent({
                                ...event,
                                event: {
                                    ...v,
                                    trigger:
                                        'AtTime' in tr
                                            ? { AtTime: { time_s: n } }
                                            : { AfterDelay: { delay_s: n } },
                                },
                            })
                        }
                        return (
                            <div
                                ref={selected ? selectedRow : null}
                                className={'event-track' + (selected ? ' active' : '')}
                                key={i}
                            >
                                <button
                                    type="button"
                                    className="truncate text-left"
                                    onClick={choose}
                                    disabled={!selected && eventDirty}
                                    title={v.id}
                                >
                                    {v.id || t(effect(v.action))}
                                </button>
                                {time != null ? (
                                    <div className="rail">
                                        <span
                                            className="duration"
                                            style={{
                                                left: (100 * time) / end + '%',
                                                width:
                                                    (100 * Math.min(duration(v), end - time)) /
                                                        end +
                                                    '%',
                                            }}
                                        />
                                        <button
                                            className="keyframe"
                                            disabled={!selected && eventDirty}
                                            style={{ left: (100 * time) / end + '%' }}
                                            aria-label={v.id + ' · ' + time + ' s'}
                                            title={t(effect(v.action))}
                                            onClick={choose}
                                            onPointerDown={(ev) => {
                                                if (!selected || ev.button !== 0) return
                                                const r =
                                                    ev.currentTarget.parentElement!.getBoundingClientRect()
                                                ev.currentTarget.setPointerCapture(ev.pointerId)
                                                setDrag({ x: r.x, width: r.width, end })
                                            }}
                                            onPointerMove={(ev) => {
                                                if (
                                                    drag &&
                                                    ev.currentTarget.hasPointerCapture(ev.pointerId)
                                                )
                                                    set(((ev.clientX - drag.x) * end) / drag.width)
                                            }}
                                            onLostPointerCapture={() => setDrag(undefined)}
                                            onKeyDown={(ev) => {
                                                if (
                                                    ev.key === 'ArrowLeft' ||
                                                    ev.key === 'ArrowRight'
                                                ) {
                                                    ev.preventDefault()
                                                    set(
                                                        time +
                                                            (ev.key === 'ArrowLeft' ? -0.1 : 0.1),
                                                    )
                                                }
                                            }}
                                        />
                                    </div>
                                ) : (
                                    <span className="condition truncate">
                                        {t(condition(tr) ?? 'Imported condition')}
                                        {tr !== 'Manual' && 'AfterEvent' in tr
                                            ? ' · ' +
                                              tr.AfterEvent.event_id +
                                              ' + ' +
                                              (tr.AfterEvent.delay_s ?? 0) +
                                              ' s'
                                            : ''}
                                    </span>
                                )}
                                <output>{time != null ? time + ' s' : '—'}</output>
                            </div>
                        )
                    })}
                </div>
            )}
        </div>
    )
}
