import { useLayoutEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useQuery } from '@tanstack/react-query'
import {
    ArrowUp,
    ArrowUpLeft,
    ArrowUpRight,
    CornerUpLeft,
    CornerUpRight,
    Flag,
    MapPin,
    Navigation,
    Route as RouteIcon,
    ChevronDown,
    ChevronUp,
} from 'lucide-react'
import { Button } from '@/components/ui/button'
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuLabel,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import * as api from '@/api/http'
import type { NetworkView } from '@/generated'
import { useUI } from '@/store/uiStore'
import { useFrameInfo, type WorkspaceData } from './useWorkspace'
import { positionOnRoute, prepareRoute, type Route } from './driveGuide'
import { GuideMap } from './GuideMap'
import { pickupStatus } from './pickupStatus'
import { PickupNote } from './PickupNote'

export type GuidedRun = {
    runId: string
    vehicle: number
    name: string
    route: Route
}

function distance(m: number) {
    return m >= 1000 ? (m / 1000).toFixed(2) + ' km' : Math.round(Math.max(m, 0)) + ' m'
}

export function DrivingRoutes({
    data,
    onLaunch,
}: {
    data: WorkspaceData
    onLaunch: (run: GuidedRun) => void
}) {
    const { t } = useTranslation()
    const { project_id: id, revision } = data.active!
    const { data: state } = useQuery({
        queryKey: ['traffic', id, revision],
        queryFn: () => api.getTrafficPlans(id),
        refetchOnWindowFocus: false,
    })
    const plans = state?.plans.plans
    if (!plans?.some((p) => p.guide)) return null
    return (
        <DropdownMenu>
            <DropdownMenuTrigger asChild>
                <Button
                    variant="ghost"
                    size="xs"
                    aria-label={t('Driving routes')}
                    disabled={data.create.isPending}
                >
                    <RouteIcon />
                    <span className="hidden sm:inline">{t('Driving routes')}</span>
                </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" side="top">
                <DropdownMenuLabel className="text-muted-foreground text-xs">
                    {t('New paused session')}
                </DropdownMenuLabel>
                {plans.map(
                    ({ name, guide }, plan_index) =>
                        guide && (
                            <DropdownMenuItem
                                key={name}
                                onSelect={() => {
                                    data.create.mutate(
                                        { plan_index, start_paused: true, wait_for_client: true },
                                        {
                                            onSuccess(frame) {
                                                const ui = useUI.getState()
                                                if (
                                                    ui.sessionId !== frame.session_id ||
                                                    frame.ego_entity_id == null ||
                                                    frame.revision !== revision
                                                )
                                                    return
                                                const vehicle = frame.ego_entity_id
                                                onLaunch({
                                                    name,
                                                    vehicle,
                                                    runId: frame.run_id,
                                                    route: prepareRoute(guide),
                                                })
                                                ui.switchMode('drive')
                                                useUI.setState({
                                                    inspector: false,
                                                    selected: 'entity',
                                                    entityId: vehicle,
                                                })
                                            },
                                        },
                                    )
                                }}
                            >
                                <span>{name}</span>
                                <span className="ml-auto pl-5 text-xs tabular-nums text-muted-foreground">
                                    {distance(prepareRoute(guide).length)}
                                </span>
                            </DropdownMenuItem>
                        ),
                )}
            </DropdownMenuContent>
        </DropdownMenu>
    )
}

const icons = {
    straight: ArrowUp,
    left: CornerUpLeft,
    right: CornerUpRight,
    merge_left: ArrowUpLeft,
    merge_right: ArrowUpRight,
    stop: MapPin,
    finish: Flag,
}

export function Directions({ run, view }: { run: GuidedRun; view: NetworkView }) {
    const { t } = useTranslation()
    const frame = useFrameInfo()
    const last = useRef(0)
    const [compact, fold] = useState(false)
    const { route } = run
    const car = frame?.snapshot.entities.find((e) => e.id === run.vehicle)
    const position = car && positionOnRoute(route, car.pose, last.current)
    useLayoutEffect(() => {
        if (position && !position.off) last.current = position.progress
    }, [position])
    if (!frame || !car || !position || frame.run_id !== run.runId) return null
    const { progress, off, done, cue } = position
    const pickup = pickupStatus(car, frame.snapshot.entities)
    const Icon = off ? Navigation : icons[done ? 'finish' : (cue?.action ?? 'straight')]
    const starting = frame.paused && frame.tick === 0 && car.control_mode === 'CoreRuleCruise'
    return (
        <section
            className="pointer-events-auto overflow-hidden rounded-lg text-white shadow-md"
            style={{
                background: '#182735',
            }}
            aria-label={t('Driving directions')}
        >
            <button
                type="button"
                className="flex items-center w-full gap-2 text-left px-3 py-2"
                style={{ background: off ? '#9f531e' : '#086858' }}
                onClick={() => fold(!compact)}
                aria-expanded={!compact}
            >
                <Icon className="size-7 shrink-0 hidden sm:block" strokeWidth={2.4} />
                <span className="min-w-0 grow leading-tight">
                    <strong className="block text-base tabular-nums">
                        {done
                            ? t('Route complete')
                            : off
                              ? t('Off route')
                              : distance((cue?.at_m ?? route.length) - progress)}
                    </strong>
                    <span className="block text-xs my-0.5">
                        {done || off ? run.name : (cue?.label ?? run.name)}
                    </span>
                </span>
                {compact ? <ChevronDown size={14} /> : <ChevronUp size={14} />}
            </button>
            {!compact && (
                <>
                    <GuideMap
                        view={view}
                        frame={frame}
                        vehicle={car}
                        route={route}
                        progress={progress}
                        passenger={pickup?.passenger}
                    />
                    {pickup && (
                        <div className="px-2.5 py-1.5 bg-emerald-950 text-emerald-100">
                            <PickupNote status={pickup} />
                        </div>
                    )}
                    <div className="text-xs flex items-center gap-2 justify-between px-2.5 py-1.5">
                        <span className="truncate">
                            {starting ? t('Take over below') : run.name}
                        </span>
                        <span className="shrink-0 tabular-nums">
                            {distance(route.length - progress)}
                        </span>
                    </div>
                </>
            )}
        </section>
    )
}
