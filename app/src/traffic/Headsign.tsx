import { useTranslation } from 'react-i18next'
import { Input } from '@/components/ui/input'

/** The simulation stores one complete UTF-8 string on each vehicle. */
export function Headsign({
    value,
    set,
    terminal = false,
}: {
    value?: string
    set: (text: string | undefined) => void
    terminal?: boolean
}) {
    const { t } = useTranslation()
    return (
        <label className="flex items-center justify-between gap-2 py-1">
            <span className="shrink-0 text-xs">
                {t(terminal ? 'Outbound display' : 'Destination sign')}
            </span>
            <Input
                key={value}
                className="h-7 min-w-0 text-xs"
                defaultValue={value ?? ''}
                placeholder={t(terminal ? 'Keep display' : 'Model default')}
                onKeyDown={(e) => {
                    if (e.nativeEvent.isComposing) return
                    if (e.key === 'Escape') e.currentTarget.value = value ?? ''
                    if (e.key === 'Enter' || e.key === 'Escape') e.currentTarget.blur()
                }}
                onChange={(e) => {
                    const el = e.currentTarget
                    const valid = new TextEncoder().encode(el.value.trim()).length <= 48
                    el.setCustomValidity(valid ? '' : t('Use up to 48 UTF-8 bytes'))
                }}
                onBlur={(e) => {
                    if (!e.currentTarget.reportValidity()) return
                    const text = e.currentTarget.value.trim() || undefined
                    if (text !== value) set(text)
                }}
            />
        </label>
    )
}
