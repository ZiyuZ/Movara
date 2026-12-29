import { useQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { CornerDownRight, Repeat2 } from 'lucide-react'
import type { Frame, StopReason, WaitCause } from '@/generated'
import { getWaitTrace } from '@/api/http'
import { Button } from '@/components/ui/button'
import { selectEntity } from '@/store/camera'
import { diagnostic } from '@/i18n'

const reasons = {
    signal: 'Traffic signal',
    passenger_stop: 'Passenger stop',
    junction_queue: 'Junction queue',
    shared_lane: 'Shared lane',
    blocked_exit: 'Blocked exit',
    merge_courtesy: 'Yielding to a merge',
    departure_delay: 'Departure delay',
    pedestrian: 'Yielding to a pedestrian',
    conflict: 'Conflicting movement',
    hazard: 'Road hazard',
    sign: 'Road sign',
    lane_change: 'Lane change',
    external_ego: 'Externally controlled vehicle',
} satisfies Record<StopReason, string>

function Cause({ cause }: { cause: WaitCause }) {
    const { t } = useTranslation()
    switch (cause.kind) {
        case 'moving':
            return t('Moving')
        case 'unresolved':
            return t('No confirmed blocker')
        case 'contact':
            return t('Contact') + ' #' + cause.contact
        case 'static_contact':
            return t(`Contact with ${cause.object}`) + ' #' + cause.object_index
        case 'following':
            return t('Following') + ' #' + cause.vehicle + ' · ' + cause.gap_m.toFixed(1) + ' m'
        case 'constraint':
            return (
                t(reasons[cause.reason]) +
                (cause.target == null ? '' : ' #' + cause.target) +
                ' · ' +
                cause.distance_m.toFixed(1) +
                ' m'
            )
    }
}

export function WaitChain({ frame, vehicle }: { frame: Frame; vehicle: number }) {
    const { t } = useTranslation()
    // A paused world only changes on explicit steps or commands. Live runs share one cache entry.
    const trace = useQuery({
        queryKey: [
            'wait-trace',
            frame.session_id,
            frame.run_id,
            vehicle,
            frame.paused || frame.waiting_for_view ? frame.snapshot.state_version : 'live',
        ],
        queryFn: ({ signal }) => getWaitTrace(frame.session_id, vehicle, signal),
        refetchInterval: frame.paused || frame.waiting_for_view || frame.faulted ? false : 900,
        staleTime: 0,
        gcTime: 0,
        retry: false,
    })
    const cycle = trace.data?.cycle_start
    return (
        <>
            <h4>{t('Wait chain')}</h4>
            {trace.isError ? (
                <div className="field-note">{diagnostic(trace.error)}</div>
            ) : trace.isPending ? (
                '…'
            ) : (
                <ol className="max-h-52 overflow-auto text-xs">
                    {trace.data.vehicles.map((step, i) => (
                        <li
                            key={step.vehicle}
                            className={
                                cycle != null && i >= cycle
                                    ? 'border-l-2 border-amber-500 pl-1'
                                    : ''
                            }
                        >
                            <Button
                                variant="ghost"
                                size="xs"
                                className="flex h-auto min-h-7 w-full justify-start gap-1 px-1 py-1 text-left whitespace-normal"
                                disabled={
                                    !frame.snapshot.entities.some((e) => e.id === step.vehicle)
                                }
                                onClick={() => selectEntity(step.vehicle, 2)}
                            >
                                {i > 0 && (
                                    <CornerDownRight className="size-3 text-muted-foreground" />
                                )}
                                <span className="font-mono text-primary">#{step.vehicle}</span>
                                <span className="flex-1">
                                    <Cause cause={step.cause} />
                                </span>
                                {step.stopped_s > 0 && (
                                    <span className="font-mono text-muted-foreground">
                                        {step.stopped_s.toFixed(1)} s
                                    </span>
                                )}
                            </Button>
                        </li>
                    ))}
                </ol>
            )}
            {cycle != null && (
                <div className="field-note flex items-center gap-1">
                    <Repeat2 className="size-3" />
                    {t('Cycle in current frame')} · #{trace.data?.vehicles[cycle].vehicle}
                </div>
            )}
        </>
    )
}
