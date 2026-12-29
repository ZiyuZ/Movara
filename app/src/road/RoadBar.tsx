import { maxDrivingLanes } from './useRoad'
import { demo } from '@/wasm/transport'
import { useTranslation } from 'react-i18next'
import {
    FilePlus2,
    FileArchive,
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
    BetweenVerticalStart,
    X,
} from 'lucide-react'
import { DropdownMenuItem as Item, DropdownMenuSeparator } from '@/components/ui/dropdown-menu'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import { Separator } from '@/components/ui/separator'
import { Hint } from '@/shell/Actions'
import { type WorkspaceData } from '@/shell/useWorkspace'
import { DrawTemplate } from './Templates'
import { Numeric } from '@/traffic/Fields'
import '@/traffic/traffic.css'
import './road.css'

type Props = { data: WorkspaceData }
export function RoadFiles({ data }: Props) {
    const { t } = useTranslation()
    const project = data.active
    return (
        <>
            <Item disabled={data.load.isPending} onSelect={data.newProject}>
                <FilePlus2 />
                {t('New project')}
            </Item>
            {project?.editable && (
                <>
                    <Item disabled={data.files.blocked} onSelect={() => data.files.download()}>
                        <Download />
                        {t('Export project')}
                        <kbd className="ml-auto">Ctrl S</kbd>
                    </Item>
                    {!demo && (
                        <Item
                            disabled={data.files.blocked}
                            onSelect={() => data.files.download('package')}
                        >
                            <FileArchive />
                            {t('Export project package')}
                            <span className="ml-auto text-muted-foreground">.zip</span>
                        </Item>
                    )}
                    <Item
                        disabled={!project.driving_lanes || data.files.blocked}
                        onSelect={() => data.files.download('xodr')}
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
    const missing = tool === 'select' && state?.editable
        ? state.roads.filter((r) => r.needs_shoulders).length
        : 0
    const subtoolHint =
        tool === 'board'
            ? `${t('Board hint')} · ${t(o.boardSide > 0 ? 'Left reverse' : 'Right forward')} · ${o.face === 'speed_limit' ? o.kph + ' km/h' : t(o.face)}`
            : tool === 'stencil'
              ? `${t('Click road to place')} · ${o.paintKind === 'other_stencil' ? o.paintText : t(o.paintKind)}`
              : tool === 'ramp'
                ? t('Pick ramp station')
                : tool === 'insert'
                  ? t('Insert hint')
                  : tool === 'crosswalk'
                    ? t('Crossing hint')
                    : tool === 'split'
                      ? t('Pick a split point')
                      : tool === 'taper'
                        ? t('Pick start and end on the road')
                        : tool === 'prepend'
                          ? t('Extend start')
                          : tool === 'extend'
                            ? t('Extend end')
                            : undefined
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
                {missing > 0 && (
                    <Hint label={t('Fill shoulders hint', { count: missing })}>
                        <Button
                            size="xs"
                            variant="outline"
                            className="road-tool"
                            disabled={blocked}
                            aria-label={t('Fill missing shoulders')}
                            onClick={() => submit([{ kind: 'fill_shoulders', width: 1.8 }])}
                        >
                            <BetweenVerticalStart />
                            <span>{t('Fill missing shoulders')} · {missing}</span>
                        </Button>
                    </Hint>
                )}
                {subtoolHint && (
                    <div className="road-subtool" role="status">
                        <span>{subtoolHint}</span>
                        {tool === 'crosswalk' && (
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
                        )}
                        <Hint label={t('Esc or right-click to cancel')}>
                            <Button
                                size="xs"
                                variant="outline"
                                onClick={() => setTool('select')}
                            >
                                <X />
                                {t('Cancel tool')}
                                <kbd>Esc</kbd>
                            </Button>
                        </Hint>
                    </div>
                )}
                {tool === 'highway' && (
                    <div className="traffic-fields">
                        <label>
                            {t('Urban street')}
                            <Switch
                                size="sm"
                                checked={o.urban}
                                onCheckedChange={(urban) => configure({ ...o, urban })}
                            />
                        </label>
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
                            max={60}
                            step={0.1}
                            value={o.median}
                            set={(median) => configure({ ...o, median })}
                        />
                        {o.urban ? (
                            <>
                                <label>
                                    {t('Dedicated cycle lanes')}
                                    <Switch
                                        size="sm"
                                        checked={o.cycleway > 0}
                                        onCheckedChange={(on) =>
                                            configure({ ...o, cycleway: on ? 2.5 : 0 })
                                        }
                                    />
                                </label>
                                {o.cycleway ? (
                                    <Numeric
                                        label={t('Cycle lanes')}
                                        unit="m"
                                        min={1.2}
                                        max={4.5}
                                        step={0.1}
                                        value={o.cycleway}
                                        set={(cycleway) => configure({ ...o, cycleway })}
                                    />
                                ) : (
                                    <p className="field-note">{t('Outer safety strip')}</p>
                                )}
                                <Numeric
                                    label={t('Sidewalks')}
                                    unit="m"
                                    min={1.5}
                                    max={6}
                                    step={0.1}
                                    value={o.sidewalk}
                                    set={(sidewalk) => configure({ ...o, sidewalk })}
                                />
                            </>
                        ) : (
                            <Numeric
                                label={t('Shoulder')}
                                unit="m"
                                min={0.25}
                                max={6}
                                step={0.05}
                                value={o.shoulder}
                                set={(shoulder) => configure({ ...o, shoulder })}
                            />
                        )}
                    </div>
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
                                                max={maxDrivingLanes}
                                                min={o.right ? 0 : 1}
                                                set={(left) => configure({ ...o, left })}
                                            />
                                            <Numeric
                                                label={t('Right lanes')}
                                                value={o.right}
                                                max={maxDrivingLanes}
                                                min={o.left ? 0 : 1}
                                                set={(right) => configure({ ...o, right })}
                                            />
                                            <label title={t('Automatic shoulder access')}>
                                                {t('Auto shoulders')}
                                                <Switch
                                                    size="sm"
                                                    checked={o.autoShoulder}
                                                    onCheckedChange={(autoShoulder) =>
                                                        configure({ ...o, autoShoulder })
                                                    }
                                                />
                                            </label>
                                        </>
                                    )}
                                    <Button
                                        size="xs"
                                        variant={o.curve ? 'secondary' : 'outline'}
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
