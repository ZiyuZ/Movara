import { CheckCircle2, UserRound } from 'lucide-react'
import { useTranslation } from 'react-i18next'
import type { PickupStatus } from './pickupStatus'

export function PickupNote({ status }: { status: PickupStatus }) {
    const { t } = useTranslation()
    const Icon =
        status.state === 'On board' || status.state === 'Passenger alighted'
            ? CheckCircle2
            : UserRound
    return (
        <div className="text-xs leading-5 tabular-nums" role="status">
            {status.service && (
                <div className="truncate" title={status.service}>
                    {status.service}
                </div>
            )}
            <strong className="flex items-center gap-1">
                <Icon size={14} aria-hidden />
                {status.id != null && `#${status.id} · `}
                {t(status.state)}
            </strong>
            {status.action && (
                <div>
                    {t(status.action)}
                    {status.metres && ` ${status.metres} m`}
                </div>
            )}
        </div>
    )
}
