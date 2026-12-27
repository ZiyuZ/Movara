import { ChevronRight, Layers, Play, Undo2, Redo2 } from 'lucide-react'
import { useTranslation } from 'react-i18next'
import { Hint } from '@/shell/Actions'
import type { WorkspaceData } from '@/shell/useWorkspace'
import { Button } from '@/components/ui/button'
import { Separator } from '@/components/ui/separator'

export function TrafficBar({ data }: { data: WorkspaceData }) {
    const { t } = useTranslation()
    const { state, plan, save, pending, draft, walk } = data.traffic
    const editing = !!draft || walk.dirty || data.traffic.eventDirty
    return (
        <div className="bar subbar trafficbar">
            <div className="flex min-w-0 items-center gap-1">
                <Hint label={t('Undo') + ' · Ctrl+Z'}>
                    <Button
                        aria-label={t('Undo')}
                        disabled={!state?.can_undo || pending || editing}
                        variant="ghost"
                        size="icon-xs"
                        onClick={() => save(false)}
                    >
                        <Undo2 />
                    </Button>
                </Hint>
                <Hint label={t('Redo') + ' · Ctrl+Shift+Z'}>
                    <Button
                        aria-label={t('Redo')}
                        disabled={!state?.can_redo || pending || editing}
                        variant="ghost"
                        size="icon-xs"
                        onClick={() => save(true)}
                    >
                        <Redo2 />
                    </Button>
                </Hint>
                <Separator orientation="vertical" />
                <span className="truncate text-muted-foreground">{data.active?.name}</span>
                {plan && (
                    <>
                        <ChevronRight className="size-3.5 shrink-0 text-muted-foreground" />
                        <Layers className="size-3.5 shrink-0 text-primary" />
                        <span className="truncate font-medium">{plan.name}</span>
                    </>
                )}
            </div>
            <Button
                size="xs"
                data-tour="run"
                disabled={!state || pending || editing || data.create.isPending}
                onClick={() => state && data.create.mutate({ plan_index: state.plans.active })}
            >
                <Play />
                {t('Run this plan')}
            </Button>
        </div>
    )
}
