import { CircleHelp } from 'lucide-react'
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip'

export function HelpTip({
    label,
    side = 'top',
}: {
    label: string
    side?: 'top' | 'right' | 'bottom' | 'left'
}) {
    return (
        <Tooltip>
            <TooltipTrigger asChild>
                <button
                    type="button"
                    tabIndex={-1}
                    className="help-tip"
                    aria-label={label}
                    onClick={(e) => {
                        e.preventDefault()
                        e.stopPropagation()
                    }}
                >
                    <CircleHelp />
                </button>
            </TooltipTrigger>
            <TooltipContent
                side={side}
                sideOffset={6}
                className="max-w-72 whitespace-normal text-left font-normal leading-relaxed"
            >
                {label}
            </TooltipContent>
        </Tooltip>
    )
}
