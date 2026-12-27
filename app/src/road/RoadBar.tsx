import { notify, report } from '@/store/notices'
import { useTranslation } from 'react-i18next'
import {
    FilePlus2,
    Download,
    Undo2,
    Redo2,
    MousePointer2,
    Route,
    RotateCw,
    Play,
    Trash2,
    Waypoints,
    Milestone,
} from 'lucide-react'
import { DropdownMenuItem as Item, DropdownMenuSeparator } from '@/components/ui/dropdown-menu'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import { Separator } from '@/components/ui/separator'
import { Hint } from '@/shell/Actions'
import { type WorkspaceData } from '@/shell/useWorkspace'
import { exportProject, exportXodr } from '@/api/http'
import { DrawTemplate } from './Templates'
import { Numeric } from '@/traffic/Fields'
import '@/traffic/traffic.css'
import './road.css'

type Props = { data: WorkspaceData }
export function RoadFiles({ data }: Props) {
    const { t } = useTranslation()
    const project = data.active
    async function download(xml: boolean) {
        if (!project) return
        const result = xml ? await exportXodr(project.project_id) : null
        const blob = result
            ? new Blob([result.xml], { type: 'application/xml' })
            : await exportProject(project.project_id)
        if (result?.warnings.length)
            notify('warning', t('Export warnings'), result.warnings.join(' '))
        const link = document.createElement('a')
        link.href = URL.createObjectURL(blob)
        link.download = project.name + (xml ? '.xodr' : '.movara.json')
        link.click()
        setTimeout(() => URL.revokeObjectURL(link.href), 10000)
    }
    return (
        <>
            <Item
                disabled={data.load.isPending}
                onSelect={() => data.load.mutate({ blank: { name: t('Untitled') } })}
            >
                <FilePlus2 />
                {t('New project')}
            </Item>
            {project?.editable && (
                <>
                    <Item
                        disabled={data.road.pending}
                        onSelect={() => download(false).catch(report)}
                    >
                        <Download />
                        {t('Export project')}
                    </Item>
                    <Item
                        disabled={!project.driving_lanes || data.road.pending}
                        onSelect={() => download(true).catch(report)}
                    >
                        <Download />
                        {t('Export OpenDRIVE')}
                    </Item>
                    <DropdownMenuSeparator />
                </>
            )}
        </>
    )
}
export function RoadBar({ data }: Props) {
    const { t } = useTranslation()
    const { state, submit, pending, tool, setTool, options: o, configure, road, remove } = data.road
    const blocked = !state?.editable || pending
    return (
        <div className="bar subbar roadbar">
            <div className="flex items-center gap-1">
                {(
                    [
                        ['Undo', Undo2, false],
                        ['Redo', Redo2, true],
                    ] as const
                ).map(([name, Icon, redo]) => (
                    <Hint key={name} label={t(name) + (redo ? ' · Ctrl+Shift+Z' : ' · Ctrl+Z')}>
                        <Button
                            aria-label={t(name)}
                            variant="ghost"
                            size="icon-xs"
                            disabled={blocked || !(redo ? state?.can_redo : state?.can_undo)}
                            onClick={() => submit(redo)}
                        >
                            <Icon />
                        </Button>
                    </Hint>
                ))}
                <Separator orientation="vertical" />
                {(
                    [
                        ['select', 'Select', MousePointer2, 'V'],
                        ['draw', 'Draw road', Route, 'R'],
                        ['ring', 'Roundabout', RotateCw, ''],
                        ['highway', 'Divided road', Milestone, ''],
                    ] as const
                ).map(([kind, label, Icon, key]) => (
                    <Hint key={kind} label={t(label) + (key ? ' · ' + key : '')}>
                        <Button
                            size="xs"
                            variant="ghost"
                            disabled={kind !== 'select' && blocked}
                            aria-label={t(label)}
                            className="road-tool"
                            data-tour={kind === 'draw' ? 'draw' : undefined}
                            aria-pressed={kind === tool}
                            onClick={() => setTool(kind)}
                        >
                            <Icon />
                            <span>{t(label)}</span>
                        </Button>
                    </Hint>
                ))}
                {tool === 'select' && (
                    <Hint label={t('Delete road') + ' · Del'}>
                        <Button
                            variant="ghost"
                            size="icon-xs"
                            aria-label={t('Delete road')}
                            className="remove-road"
                            disabled={blocked || !road || road.read_only}
                            onClick={remove}
                        >
                            <Trash2 />
                        </Button>
                    </Hint>
                )}
                {tool === 'board' && (
                    <span className="text-primary">
                        {t('Board hint')} · {t(o.boardSide > 0 ? 'Left reverse' : 'Right forward')}{' '}
                        · {o.face === 'speed_limit' ? o.kph + ' km/h' : t(o.face)}
                    </span>
                )}
                {tool === 'stencil' && (
                    <span className="text-primary">
                        {t('Click road to place')} ·{' '}
                        {o.paintKind === 'other_stencil' ? o.paintText : t(o.paintKind)}
                    </span>
                )}
                {tool === 'ramp' && <span className="text-primary">{t('Pick ramp station')}</span>}
                {tool === 'highway' && (
                    <div className="traffic-fields">
                        <Numeric
                            label={t('Lanes per side')}
                            min={1}
                            max={6}
                            value={o.highwayLanes}
                            set={(highwayLanes) => configure({ ...o, highwayLanes })}
                        />
                        <Numeric
                            label={t('Lane width')}
                            unit="m"
                            min={2.5}
                            max={5}
                            step={0.1}
                            value={o.highwayWidth}
                            set={(highwayWidth) => configure({ ...o, highwayWidth })}
                        />
                        <Numeric
                            label={t('Median')}
                            unit="m"
                            min={1.5}
                            max={30}
                            step={0.1}
                            value={o.median}
                            set={(median) => configure({ ...o, median })}
                        />
                        <Numeric
                            label={t('Shoulder')}
                            unit="m"
                            min={0.25}
                            max={6}
                            step={0.05}
                            value={o.shoulder}
                            set={(shoulder) => configure({ ...o, shoulder })}
                        />
                    </div>
                )}
                {tool === 'insert' && <span className="text-primary">{t('Insert hint')}</span>}
                {tool === 'crosswalk' && (
                    <>
                        <span className="text-primary">{t('Crossing hint')}</span>
                        <div className="traffic-fields">
                            <Numeric
                                label={t('Crosswalk width')}
                                value={o.crossWidth}
                                min={0.5}
                                max={12}
                                step={0.1}
                                unit="m"
                                set={(v) => configure({ ...o, crossWidth: v })}
                            />
                        </div>
                    </>
                )}
                {tool === 'split' && (
                    <span className="text-primary">{t('Pick a split point')}</span>
                )}
                {tool === 'taper' && (
                    <span className="text-primary">{t('Pick start and end on the road')}</span>
                )}
                {(tool === 'draw' || tool === 'ring') && (
                    <>
                        <Separator orientation="vertical" />
                        <div className="traffic-fields">
                            {tool === 'draw' ? (
                                <>
                                    {state?.next_road_id && <DrawTemplate editor={data.road} />}
                                    {!o.template && (
                                        <>
                                            <Numeric
                                                label={t('Left lanes')}
                                                value={o.left}
                                                max={4}
                                                min={o.right ? 0 : 1}
                                                set={(left) => configure({ ...o, left })}
                                            />
                                            <Numeric
                                                label={t('Right lanes')}
                                                value={o.right}
                                                max={4}
                                                min={o.left ? 0 : 1}
                                                set={(right) => configure({ ...o, right })}
                                            />
                                        </>
                                    )}
                                    <Button
                                        size="xs"
                                        variant="ghost"
                                        aria-pressed={o.curve}
                                        onClick={() => configure({ ...o, curve: !o.curve })}
                                    >
                                        <Waypoints />
                                        {t('Curve')}
                                    </Button>
                                </>
                            ) : (
                                <>
                                    <Numeric
                                        label={t('Radius')}
                                        value={o.radius}
                                        min={10}
                                        max={500}
                                        set={(radius) => configure({ ...o, radius })}
                                        unit="m"
                                    />
                                    <Numeric
                                        label={t('Arms')}
                                        value={o.arms}
                                        min={3}
                                        max={6}
                                        set={(arms) => configure({ ...o, arms })}
                                    />
                                    <Numeric
                                        label={t('Lanes')}
                                        value={o.lanes}
                                        min={1}
                                        max={256}
                                        set={(lanes) => configure({ ...o, lanes })}
                                    />
                                </>
                            )}
                            <label>
                                {t('Crosswalks')}
                                <Switch
                                    size="sm"
                                    checked={o.crossing}
                                    onCheckedChange={(crossing) => configure({ ...o, crossing })}
                                />
                            </label>
                        </div>
                    </>
                )}
                {state && !state.editable && <span>{t('View only')}</span>}
            </div>
            <Button
                size="xs"
                disabled={!data.active?.driving_lanes || pending || data.create.isPending}
                onClick={() => data.create.mutate({})}
            >
                <Play />
                {t('Run network')}
            </Button>
        </div>
    )
}
