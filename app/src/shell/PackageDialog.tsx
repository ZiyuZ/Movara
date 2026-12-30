import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { FileArchive, LoaderCircle } from 'lucide-react'
import { Button } from '@/components/ui/button'
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogTitle,
} from '@/components/ui/dialog'
import type { ImportStage, PackageChoice } from '@/api/package'
import { diagnostic } from '@/i18n'
import { downloadSize } from '@/lib/bytes'
import type { WorkspaceData } from './useWorkspace'

export function PackageDialog({
    data,
    pack,
}: {
    data: WorkspaceData
    pack: NonNullable<WorkspaceData['pack']>
}) {
    const { t } = useTranslation()
    const { summary: m, file } = pack
    const [part, choose] = useState<PackageChoice['part']>('all')
    const [target, pick] = useState(
        data.active?.editable && data.active.driving_lanes ? data.active.project_id : '',
    )
    const { isPending, error } = data.load
    const [stage, setStage] = useState<'read' | ImportStage>('read')
    const phases = {
        read: t('Reading project'),
        check: t('Checking project'),
        build: t('Building road network'),
        traffic: t('Checking traffic plans'),
    }
    const targets = data.projects.filter((p) => p.editable && p.driving_lanes)
    const selected = part === 'traffic' ? targets.find((p) => p.project_id === target) : undefined
    const options = [
        ['all', t('Full project'), t('Open the scene and run the active traffic plan.')],
        [
            'static',
            t('Static scene only'),
            t('Keep the roads, scenery and basemap. Start with no traffic.'),
        ],
        [
            'traffic',
            t('Traffic only'),
            t('Import plans, signals, routes, events and vehicle models.'),
        ],
    ] as const
    const facts = [
        m.roads + ' ' + t('roads in package'),
        m.plans + ' ' + t('plans in package'),
        m.vehicles ? t('Vehicle models') + ' × ' + m.vehicles : '',
        m.vehicle_details ? t('Close-up variants') + ' × ' + m.vehicle_details : '',
        m.scene ? t('Scene model') + (m.tiles ? ' + ' + m.tiles + ' ' + t('tiles') : '') : '',
        m.aerial ? t('Satellite basemap') : '',
        m.opendrive ? 'OpenDRIVE' : '',
    ]
    const disabled = isPending || (part === 'traffic' && !!target && !selected)
    return (
        <Dialog
            open
            onOpenChange={(open) => {
                if (!open) data.closePackage()
            }}
        >
            <DialogContent
                showCloseButton={!isPending}
                className="max-h-[90dvh] gap-0 overflow-y-auto rounded-sm p-0 sm:max-w-[456px]"
            >
                <div className="min-w-0 border-b px-4 py-3">
                    <DialogTitle className="flex items-center gap-2 pr-6">
                        <FileArchive className="size-4" />
                        {t('Import project package')}
                    </DialogTitle>
                    <DialogDescription className="mt-2 flex gap-2 text-xs">
                        <span className="truncate" title={file.name}>{t(m.name)}</span>
                        <span className="shrink-0 tabular-nums">{downloadSize(file.size, 0)}</span>
                    </DialogDescription>
                    <ul className="mt-1 flex flex-wrap gap-x-4 text-xs leading-relaxed text-muted-foreground">
                        {facts.filter(Boolean).map((fact) => (
                            <li key={fact}>{fact}</li>
                        ))}
                    </ul>
                </div>
                <form
                    className="min-w-0"
                    onSubmit={(event) => {
                        event.preventDefault()
                        if (disabled) return
                        setStage('read')
                        data.load.mutate({ file, part, target: selected, onStage: setStage })
                    }}
                >
                    <fieldset
                        disabled={isPending}
                        aria-label={t('Import options')}
                        className="min-w-0 px-2 py-2 disabled:opacity-60"
                    >
                        {options.map(([key, title, description]) => (
                            <label
                                key={key}
                                className="flex gap-2.5 px-2 py-2 text-xs has-checked:bg-accent has-focus-visible:outline has-focus-visible:outline-primary"
                            >
                                <input
                                    type="radio"
                                    className="mt-0.5 size-3.5 shrink-0 accent-primary"
                                    name="part"
                                    value={key}
                                    checked={part === key}
                                    onChange={() => {
                                        choose(key)
                                        data.load.reset()
                                    }}
                                />
                                <span className="grid gap-0.5">
                                    <span className="font-medium">{title}</span>
                                    <span className="leading-relaxed text-muted-foreground">
                                        {description}
                                    </span>
                                </span>
                            </label>
                        ))}
                        {part === 'traffic' && (
                            <label className="mt-2 grid gap-1.5 pr-2 pl-8 text-xs">
                                {t('Road network to use')}
                                <select
                                    className="h-7 min-w-0 rounded-sm border bg-background px-1.5"
                                    value={target}
                                    onChange={(e) => {
                                        pick(e.target.value)
                                        data.load.reset()
                                    }}
                                >
                                    <option value="">
                                        {t('Roads from this package, without scenery')}
                                    </option>
                                    {targets.map((p) => (
                                        <option key={p.project_id} value={p.project_id}>
                                            {p.name} · {p.project_id.slice(0, 8)} · r{p.revision}
                                        </option>
                                    ))}
                                </select>
                            </label>
                        )}
                    </fieldset>
                    {error && (
                        <p role="alert" className="px-4 pb-2 text-xs text-destructive">
                            {diagnostic(error)}
                        </p>
                    )}
                    <div className="border-t bg-muted/30 px-4 py-3 text-xs">
                        <p role="status" className="mb-3 flex items-center gap-2 text-muted-foreground">
                            {isPending ? (
                                <>
                                    <LoaderCircle className="size-3.5 shrink-0 motion-safe:animate-spin" />
                                    {phases[stage]}
                                    <span className="font-mono tabular-nums">
                                        ({Object.keys(phases).indexOf(stage) + 1}/{Object.keys(phases).length})
                                    </span>
                                </>
                            ) : (
                                t('A new project will be created. Existing projects and runs stay unchanged.')
                            )}
                        </p>
                        <DialogFooter className="flex-row justify-end">
                            <Button
                                type="button"
                                variant="outline"
                                disabled={isPending}
                                onClick={data.closePackage}
                            >
                                {t('Cancel')}
                            </Button>
                            <Button type="submit" disabled={disabled}>
                                {t('Import as new project')}
                            </Button>
                        </DialogFooter>
                    </div>
                </form>
            </DialogContent>
        </Dialog>
    )
}
