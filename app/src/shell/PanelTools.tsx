import { useRef, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { ChevronDown, ListTree, Search, SlidersHorizontal, X } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from '@/components/ui/collapsible'
import { Input } from '@/components/ui/input'
import { useUI } from '@/store/uiStore'
import { Hint } from './Actions'

export function ClosePanel({ panel }: { panel: 'outline' | 'inspector' | 'drawer' }) {
    const { t } = useTranslation()
    const name = panel === 'outline' ? 'Outline' : panel === 'inspector' ? 'Inspector' : 'Replay'
    const label = t('Close') + ' · ' + t(name)
    return (
        <Hint label={label}>
            <Button
                size="icon-xs"
                variant="ghost"
                className="close-panel"
                aria-label={label}
                onClick={() => useUI.getState().toggle(panel)}
            >
                <X />
            </Button>
        </Hint>
    )
}

export function PanelTitle({
    panel,
    title,
    children,
}: {
    panel: 'outline' | 'inspector'
    title: string
    children?: ReactNode
}) {
    const Icon = panel === 'outline' ? ListTree : SlidersHorizontal
    return (
        <div className="panel-title">
            <Icon />
            <h2 className="truncate" title={title}>
                {title}
            </h2>
            {children}
            <ClosePanel panel={panel} />
        </div>
    )
}

export function OutlineFilter({
    label,
    value,
    onChange,
}: {
    label: string
    value: string
    onChange: (value: string) => void
}) {
    const { t } = useTranslation()
    const input = useRef<HTMLInputElement>(null)
    return (
        <div className="outline-filter">
            <Search />
            <Input
                ref={input}
                placeholder={label}
                aria-label={label}
                value={value}
                onChange={(event) => onChange(event.target.value)}
                onKeyDown={(event) => {
                    if (event.key === 'Escape' && !event.nativeEvent.isComposing) {
                        if (value) onChange('')
                        else event.currentTarget.blur()
                        event.stopPropagation()
                    }
                }}
            />
            {value && (
                <Button
                    variant="ghost"
                    size="icon-xs"
                    aria-label={t('Clear')}
                    onClick={() => {
                        onChange('')
                        input.current?.focus()
                    }}
                >
                    <X />
                </Button>
            )}
        </div>
    )
}

export function Section({
    label,
    count,
    children,
    actions,
    expanded = true,
    showEmpty = false,
}: {
    label: string
    count: number
    children: ReactNode
    actions?: ReactNode
    expanded?: boolean
    showEmpty?: boolean
}) {
    const { t } = useTranslation()
    return (
        <Collapsible defaultOpen={expanded}>
            <div className="section-head">
                <CollapsibleTrigger className="section-label">
                    <ChevronDown />
                    <span className="section-name truncate">{label}</span>
                    <span className="section-count">{count}</span>
                </CollapsibleTrigger>
                {actions && <div className="section-actions">{actions}</div>}
            </div>
            <CollapsibleContent>
                {!count && showEmpty ? <div className="empty">{t('None')}</div> : children}
            </CollapsibleContent>
        </Collapsible>
    )
}
