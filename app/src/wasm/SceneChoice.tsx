import { useState } from 'react'
import { Switch } from '@/components/ui/switch'
import { useTranslation } from 'react-i18next'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import { squareFiles } from '@/lib/streetFiles'
import { assetBytes } from '@/store/downloads'
import { downloadSize } from '@/lib/bytes'

export function SceneChoice({ offerDrive, choose, cancel }: {
    offerDrive: boolean
    choose: (edition: keyof typeof squareFiles, drive: boolean) => void
    cancel: () => void
}) {
    const { t } = useTranslation()
    const [drive, setDrive] = useState(offerDrive)
    return (
        <Dialog open onOpenChange={cancel}>
            <DialogContent className="sm:max-w-sm gap-2 p-4">
                <DialogTitle>{t('Square detail')}</DialogTitle>
                <DialogDescription className="mb-1 text-xs">
                    {t('Scene download hint')}
                </DialogDescription>
                {(['compact', 'full'] as const).map((key) => (
                    <button key={key} onClick={() => choose(key, drive)}
                        className="grid grid-cols-[1fr_auto] items-center rounded-sm border p-3 text-left text-xs hover:bg-accent focus-visible:outline-ring">
                        <strong>{t(key === 'compact' ? 'Compact scenery' : 'Full scenery')}</strong>
                        <span className="font-mono">{downloadSize(assetBytes(squareFiles[key]), 0)}</span>
                        <span className="col-span-2 mt-1 text-muted-foreground">
                            {t(key === 'compact' ? 'Compact scenery description' : 'Full scenery description')}
                        </span>
                    </button>
                ))}
                {offerDrive && (
                    <label className="mt-1 flex items-center justify-between text-xs">
                        {t('Open in driving view')}
                        <Switch checked={drive} onCheckedChange={setDrive} />
                    </label>
                )}
            </DialogContent>
        </Dialog>
    )
}
