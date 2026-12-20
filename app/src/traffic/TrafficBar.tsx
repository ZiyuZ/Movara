import { Play, Undo2, Redo2 } from 'lucide-react'
import { useTranslation } from 'react-i18next'
import { Hint } from '@/shell/Actions'
import type { WorkspaceData } from '@/shell/useWorkspace'
import { Button } from '@/components/ui/button'

export function TrafficBar({ data }: { data: WorkspaceData }) {
    const { t } = useTranslation()
    const { state, plan, save, pending, draft } = data.traffic
    return (
        <div className="bar subbar">
            <div className="flex items-center gap-1">
                <Hint label={t('Undo') + ' · Ctrl+Z'}>
                    <Button
                        aria-label={t('Undo')}
                        disabled={!state?.can_undo || pending || !!draft}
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
                        disabled={!state?.can_redo || pending || !!draft}
                        variant="ghost"
                        size="icon-xs"
                        onClick={() => save(true)}
                    >
                        <Redo2 />
                    </Button>
                </Hint>
                <span className="mx-2 text-muted-foreground">{data.active?.name}</span>
                {plan?.name}
            </div>
            <Button
                size="xs"
                disabled={!state || pending || !!draft || data.create.isPending}
                onClick={() => state && data.create.mutate({ plan_index: state.plans.active })}
            >
                <Play />
                {t('Run this plan')}
            </Button>
        </div>
    )
}
