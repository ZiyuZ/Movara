import { planTitle } from '@/i18n/planTitle'
import { useUI } from '@/store/uiStore'
import { ChevronRight, Layers, Play, Undo2, Redo2, X } from 'lucide-react'
import { useTranslation } from 'react-i18next'
import { Hint } from '@/shell/Actions'
import type { WorkspaceData } from '@/shell/useWorkspace'
import { Button } from '@/components/ui/button'
import { Separator } from '@/components/ui/separator'

export function TrafficBar({ data }: { data: WorkspaceData }) {
    const { t } = useTranslation()
    const inspectorOpen = useUI((s) => s.inspector)
    const { state, plan, save, pending, dirty, inspect } = data.traffic
    return (
        <div className="bar subbar trafficbar">
            <div className="flex min-w-0 items-center gap-1">
                <Hint label={t('Undo') + ' · Ctrl+Z'}>
                    <Button
                        aria-label={t('Undo')}
                        disabled={!state?.can_undo || pending || dirty}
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
                        disabled={!state?.can_redo || pending || dirty}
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
                        <span className="truncate font-medium">{planTitle(plan.name)}</span>
                    </>
                )}
            </div>
            {dirty ? (
                <div className="flex items-center gap-1.5">
                    {inspectorOpen ? (
                        <span className="text-xs text-muted-foreground">
                            {t('Draft active in inspector')}
                        </span>
                    ) : (
                        <Button
                            size="xs"
                            variant="outline"
                            onClick={() => useUI.setState({ inspector: true })}
                        >
                            {t('Review pending draft')}
                        </Button>
                    )}
                    <Button size="xs" variant="outline" onClick={() => inspect()}>
                        <X />
                        {t('Discard draft')}
                        <kbd>Esc</kbd>
                    </Button>
                </div>
            ) : (
                <Button
                    size="xs"
                    data-tour="run"
                    disabled={!state || pending || data.create.isPending}
                    onClick={() => state && data.create.mutate({ plan_index: state.plans.active })}
                >
                    <Play />
                    {t('Run this plan')}
                </Button>
            )}
        </div>
    )
}
