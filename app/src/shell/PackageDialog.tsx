import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Layers3, Map, CarFront, FileArchive, LoaderCircle, Check } from 'lucide-react'
import { Button } from '@/components/ui/button'
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogTitle,
} from '@/components/ui/dialog'
import type { PackageChoice } from '@/api/package'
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
    const targets = data.projects.filter((p) => p.editable && p.driving_lanes)
    const selected = part === 'traffic' ? targets.find((p) => p.project_id === target) : undefined
    const options = [
        ['all', Layers3, t('Full project'), t('Open the scene and run the active traffic plan.')],
        [
            'static',
            Map,
            t('Static scene only'),
            t('Keep the roads, scenery and basemap. Start with no traffic.'),
        ],
        [
            'traffic',
            CarFront,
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
    return (
        <Dialog
            open
            onOpenChange={(open) => {
                if (!open) data.closePackage()
            }}
        >
            <DialogContent
                showCloseButton={!isPending}
                className="max-h-[90dvh] overflow-y-auto sm:max-w-[456px]"
            >
                <div>
                    <DialogTitle className="flex gap-2 items-center">
                        <FileArchive className="size-4" />
                        {t('Import project package')}
                    </DialogTitle>
                    <DialogDescription className="mt-2 truncate" title={file.name}>
                        {t(m.name)} · {downloadSize(file.size, 0)}
                    </DialogDescription>
                    <div className="mt-2 flex flex-wrap gap-1 text-[11px]">
                        {facts.filter(Boolean).map((f) => (
                            <span key={f} className="rounded-sm bg-muted px-2 py-1">
                                {f}
                            </span>
                        ))}
                    </div>
                </div>
                {isPending ? (
                    <div role="status" className="flex flex-col gap-3 py-4">
                        <span className="flex items-center gap-2 text-sm">
                            <LoaderCircle className="size-4 animate-spin" />
                            {t('Checking package and compiling roads')}
                        </span>
                        <div
                            role="progressbar"
                            aria-label={t('Import project package')}
                            className="h-1 overflow-hidden bg-muted"
                        >
                            <div className="package-progress h-full w-1/3 bg-primary" />
                        </div>
                        <p className="text-xs text-muted-foreground">
                            {t('Validating lane connections and traffic references.')}
                        </p>
                    </div>
                ) : (
                    <>
                        <fieldset className="grid gap-2" aria-label={t('Import project package')}>
                            {options.map(([key, Icon, title, description]) => (
                                <label
                                    key={key}
                                    className="cursor-pointer has-checked:border-primary has-checked:bg-primary/5 has-focus-visible:ring-2 has-focus-visible:ring-ring flex gap-3 items-start p-3 rounded-md border hover:bg-accent/40"
                                >
                                    <input
                                        type="radio"
                                        className="sr-only"
                                        name="part"
                                        value={key}
                                        checked={part === key}
                                        onChange={() => {
                                            choose(key)
                                            data.load.reset()
                                        }}
                                    />
                                    <Icon className="mt-0.5 size-4 shrink-0" />
                                    <span className="grid gap-1">
                                        <span className="text-sm font-medium">{title}</span>
                                        <span className="text-xs text-muted-foreground leading-relaxed">
                                            {description}
                                        </span>
                                    </span>
                                    {part === key && (
                                        <Check className="ml-auto shrink-0 size-4 text-primary" />
                                    )}
                                </label>
                            ))}
                        </fieldset>
                        {part === 'traffic' && (
                            <label className="grid gap-2 text-xs">
                                {t('Road network to use')}
                                <select
                                    className="h-8 w-full rounded-sm border px-2 bg-background text-sm"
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
                        <p className="text-xs text-muted-foreground">
                            {t(
                                'A new project will be created. Existing projects and runs stay unchanged.',
                            )}
                        </p>
                        {error && (
                            <p role="alert" className="text-xs text-destructive">
                                {diagnostic(error)}
                            </p>
                        )}
                        <DialogFooter>
                            <Button variant="outline" onClick={data.closePackage}>
                                {t('Cancel')}
                            </Button>
                            <Button
                                disabled={part === 'traffic' && !!target && !selected}
                                onClick={() => data.load.mutate({ file, part, target: selected })}
                            >
                                {t('Import as new project')}
                            </Button>
                        </DialogFooter>
                    </>
                )}
            </DialogContent>
        </Dialog>
    )
}
