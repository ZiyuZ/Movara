import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { Plus, Zap, X, Copy, History } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { getSessionEvents } from '@/api/http'
import { report } from '@/store/notices'
import { useUI } from '@/store/uiStore'
import { recorder } from '@/store/recorder'
import type { WorkspaceData } from '@/shell/useWorkspace'
import type { Frame, EnvironmentState, Command, ScenarioEvent } from '@/generated'
import { condition, effect, due, unique, newEvent } from './model'
import { EventEditor, type Draft } from './EventEditor'

type Props = {
    data: WorkspaceData
    frame: Frame
    weather: Record<string, EnvironmentState>
    writable: boolean
}

// A late joiner can see the outcome, but can only seek attempts actually recorded here.
function attemptFrames(frame: Frame) {
    const results = new Map<string, number>()
    for (const log of recorder.logs()) {
        if (!('event' in log) || log.tick > frame.tick) continue
        const e = log.event
        const attempt =
            'ScenarioEventTriggered' in e
                ? e.ScenarioEventTriggered
                : 'ScenarioEventSkipped' in e
                  ? e.ScenarioEventSkipped
                  : undefined
        if (attempt) results.set(attempt.event_id, log.index)
    }
    return results
}
export function LiveEvents({ data, frame, weather, writable }: Props) {
    const { t } = useTranslation()
    const [draft, edit] = useState<Draft>()
    const [busy, pending] = useState(false)
    const status = frame.snapshot.event_statuses ?? []
    const ids = status.map((v) => v.id)
    const query = useQuery({
        queryKey: ['session-events', frame.session_id, frame.run_id, ids],
        enabled: !!ids.length,
        queryFn: ({ signal }) => getSessionEvents(frame.session_id, signal),
        staleTime: Infinity,
        gcTime: 30000,
    })
    const definitions = query.data ?? []
    const ego = frame.snapshot.entities.find((e) => e.id === frame.ego_entity_id)
    const results = attemptFrames(frame)
    async function send(command: Command) {
        if (busy || !writable || frame.run_id !== useUI.getState().runId) return
        pending(true)
        try {
            await data.client.submit(command)
            edit(undefined)
        } catch (error) {
            report(error)
        } finally {
            pending(false)
        }
    }
    function add(copy?: ScenarioEvent) {
        const id = unique(copy?.id ?? t('Event'), ids)
        edit({ event: copy ? { ...copy, id } : newEvent(id, 'Manual') })
    }
    if (writable && draft)
        return (
            <>
                <div className="field-note">{t('Run only note')}</div>
                <EventEditor
                    ctx={{
                        surfaces: data.network.data?.road_surfaces,
                        ids,
                        now: frame.sim_time,
                        weather,
                        junctions: new Map(
                            frame.snapshot.junction_signals.map((s) => [
                                s.junction_id,
                                s.phasing_scheme,
                            ]),
                        ),
                        origin: ego?.pose.position ?? { x: 0, y: 0, z: 0 },
                    }}
                    events={definitions}
                    draft={draft}
                    change={edit}
                    frame={frame}
                    busy={busy}
                    cancel={() => edit(undefined)}
                    execute={send}
                    apply={(v) => send({ RegisterScenarioEvents: { events: [v] } })}
                />
            </>
        )
    return (
        <>
            <div className="flex items-center justify-between py-1">
                <strong>
                    {t('Experiment events')} · {ids.length}
                </strong>
                {writable && (
                    <Button size="xs" disabled={busy} onClick={() => add()}>
                        <Plus />
                        {t('New event')}
                    </Button>
                )}
            </div>
            <div className="field-note">{t('Run only note')}</div>
            {status.map((s) => {
                const v = definitions.find((e) => e.id === s.id)
                const result = results.get(s.id)
                const recorded =
                    result != null &&
                    recorder
                        .at(result)
                        ?.snapshot.event_statuses?.some(
                            (v) => v.id === s.id && v.attempts === s.attempts,
                        )
                const signalId =
                    v && 'SignalOverride' in v.action ? v.action.SignalOverride.junction_id : null
                const signal = frame.snapshot.junction_signals.find(
                    (j) => j.junction_id === signalId,
                )
                const tr = v?.trigger
                const time = tr && due(tr)
                const live = s.phase === 'Armed' || s.phase === 'Queued' || s.phase === 'Running'
                return (
                    <div key={s.id} className="event-card">
                        <div className="flex gap-2">
                            <b>{s.id}</b>
                            <span className="phase" data-phase={s.phase}>
                                {t(s.phase)}
                            </span>
                        </div>
                        {v && tr && (
                            <div className="field-note">
                                {t(effect(v.action))} · {t(condition(tr) ?? 'Imported condition')}
                                {time != null && ' ' + time + ' s'}
                                {tr !== 'Manual' &&
                                    'AfterEvent' in tr &&
                                    ' · ' +
                                        tr.AfterEvent.event_id +
                                        ' + ' +
                                        (tr.AfterEvent.delay_s ?? 0) +
                                        ' s'}
                            </div>
                        )}
                        {signal && (
                            <div className="field-note">
                                {t('Signal phase')} #{signal.junction_id} · {t(signal.phase)}
                            </div>
                        )}
                        {s.skip_reason && (
                            <div className="text-destructive">{t(s.skip_reason)}</div>
                        )}
                        <div className="flex flex-wrap gap-1 items-center">
                            {s.last_attempt_s != null && (
                                <small>
                                    {t('Last attempt')} {s.last_attempt_s.toFixed(2)} s · ×{s.attempts}
                                    {s.target_id != null ? ' · #' + s.target_id : ''}
                                </small>
                            )}
                            {recorded && (
                                <Button
                                    size="icon-xs"
                                    variant="ghost"
                                    title={t('Replay')}
                                    aria-label={t('Replay')}
                                    onClick={() => {
                                        recorder.seek(result)
                                        useUI.setState({ drawer: true })
                                    }}
                                >
                                    <History />
                                </Button>
                            )}
                            {writable && (
                                <>
                                    <span className="flex-1" />
                                    {s.phase === 'Armed' && (
                                        <Button
                                            variant="outline"
                                            size="xs"
                                            disabled={busy}
                                            title={t('Trigger now')}
                                            aria-label={t('Trigger now')}
                                            onClick={() =>
                                                send({
                                                    TriggerScenarioEventNow: { event_id: s.id },
                                                })
                                            }
                                        >
                                            <Zap />
                                            {t('Trigger now')}
                                        </Button>
                                    )}
                                    {v && (
                                        <Button
                                            size="icon-xs"
                                            variant="ghost"
                                            aria-label={t('Duplicate event')}
                                            title={t('Duplicate event')}
                                            onClick={() => add(v)}
                                        >
                                            <Copy />
                                        </Button>
                                    )}
                                    {live && (
                                        <Button
                                            size="icon-xs"
                                            variant="ghost"
                                            disabled={busy}
                                            aria-label={t('Cancel')}
                                            title={t('Cancel')}
                                            onClick={() =>
                                                send({ CancelScenarioEvent: { event_id: s.id } })
                                            }
                                        >
                                            <X />
                                        </Button>
                                    )}
                                </>
                            )}
                        </div>
                    </div>
                )
            })}
            {writable && (
                <>
                    <h4>{t('Quick interventions')}</h4>
                    <Button
                        className="w-full mb-1"
                        variant="outline"
                        size="xs"
                        disabled={busy || !ego}
                        onClick={() => send('TriggerSuddenCross')}
                    >
                        {t('Sudden cross')}
                    </Button>
                    <Button
                        className="w-full"
                        variant="outline"
                        size="xs"
                        disabled={busy || !frame.snapshot.hazards.length}
                        onClick={() => send('ClearHazards')}
                    >
                        {t('Clear Hazards')} · {frame.snapshot.hazards.length}
                    </Button>
                </>
            )}
        </>
    )
}
