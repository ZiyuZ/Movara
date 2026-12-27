import { useSyncExternalStore } from 'react'
import { useTranslation } from 'react-i18next'
import { Activity, Download, History, ListChecks, Pause, Play, StepBack, StepForward } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Slider } from '@/components/ui/slider'
import { ScrollArea } from '@/components/ui/scroll-area'
import { Tabs, TabsList, TabsTrigger, TabsContent } from '@/components/ui/tabs'
import { ClosePanel } from '@/shell/PanelTools'
import { Hint } from '@/shell/Actions'
import { recordingRange, useFrameInfo } from '@/shell/useWorkspace'
import { recorder, type LogEntry } from '@/store/recorder'
import { frameBuffer } from '@/store/frameBuffer'
import { useUI } from '@/store/uiStore'
import { navigate, selectEntity } from '@/store/camera'
import type { Frame } from '@/generated'
import { i18n } from '@/i18n'

function detail(item: LogEntry) {
    const t = i18n.t.bind(i18n)
    if ('impact' in item) {
        const h = item.impact
        return (
            t('Impact') +
            '  #' +
            h.first +
            ' ↔ #' +
            h.second +
            ' · ' +
            (h.relative_speed_mps * 3.6).toFixed(1) +
            ' km/h'
        )
    }
    const e = item.event
    if ('ScenarioEventTriggered' in e) {
        const v = e.ScenarioEventTriggered
        return (
            v.event_id + ' · ' + t('Triggered') + (v.target_id == null ? '' : '  #' + v.target_id)
        )
    }
    if ('ScenarioEventSkipped' in e) {
        const v = e.ScenarioEventSkipped
        return v.event_id + ' · ' + t('Skipped') + ' · ' + t(v.reason)
    }
    return e.ScenarioEventCompleted.event_id + ' · ' + t('Completed')
}
function focus(id: number) {
    selectEntity(id)
    navigate('focus')
}
function jump(log: LogEntry) {
    recorder.seek(log.index)
    const id =
        'impact' in log
            ? log.impact.first
            : 'ScenarioEventTriggered' in log.event
              ? log.event.ScenarioEventTriggered.target_id
              : null
    if (id != null && recorder.selected()?.snapshot.entities.some((e) => e.id === id)) focus(id)
}
function Timeline({ frame, logs }: { frame: Frame; logs: LogEntry[] }) {
    const { t } = useTranslation()
    const { index, first, last, playing, speed } = recorder.state()
    const marks = new Map<number, LogEntry>()
    for (const item of logs)
        if (!marks.has(item.index) || 'impact' in item) marks.set(item.index, item)
    return (
        <div className="timeline">
            <div className="playback-tools">
                <Button
                    size="icon-xs"
                    variant="ghost"
                    disabled={index === first}
                    aria-label={t('Previous frame')}
                    onClick={() => recorder.seek(index - 1)}
                >
                    <StepBack />
                </Button>
                <Button
                    size="icon-xs"
                    variant="secondary"
                    disabled={first === last}
                    aria-label={playing ? t('Pause replay') : t('Play replay')}
                    onClick={recorder.toggle}
                >
                    {playing ? <Pause /> : <Play />}
                </Button>
                <Button
                    size="icon-xs"
                    variant="ghost"
                    disabled={index === last}
                    aria-label={t('Next frame')}
                    onClick={() => recorder.seek(index + 1)}
                >
                    <StepForward />
                </Button>
                <code>
                    {t('Tick')} {frame.tick} · {frame.sim_time.toFixed(2)} s
                </code>
                {[0.5, 1, 2].map((rate) => (
                    <Button
                        variant={speed === rate ? 'secondary' : 'ghost'}
                        size="xs"
                        key={rate}
                        aria-pressed={speed === rate}
                        onClick={() => recorder.rate(rate)}
                    >
                        {rate}×
                    </Button>
                ))}
            </div>
            <div className="scrub">
                {[...marks.values()].map((item) => (
                    <Hint key={item.index} label={detail(item)}>
                        <Button
                            size="icon-xs"
                            variant="ghost"
                            className={'marker ' + ('impact' in item ? 'hit' : '')}
                            aria-label={detail(item)}
                            style={{
                                left:
                                    (100 * (item.index - first)) / Math.max(1, last - first) + '%',
                            }}
                            onClick={() => jump(item)}
                        />
                    </Hint>
                ))}
                <Slider
                    aria-label={t('Replay')}
                    value={[index]}
                    min={first}
                    max={Math.max(first + 1, last)}
                    disabled={first === last}
                    step={1}
                    onValueChange={([v]) => recorder.seek(v)}
                />
            </div>
            <div className="flex justify-between text-muted-foreground">
                <code>{recorder.at(first)?.sim_time.toFixed(2)} s</code>
                <span>
                    {last - first + 1} {t('frames')}
                </span>
                <code>{recorder.at(last)?.sim_time.toFixed(2)} s</code>
            </div>
        </div>
    )
}
function Telemetry({ frame }: { frame: Frame }) {
    const { t } = useTranslation()
    const { entities, active_contacts } = frame.snapshot
    const cars = entities.filter((e) => e.kind === 'BackgroundVehicle' || e.kind === 'EgoVehicle')
    const bikes = entities.filter((e) => e.kind === 'Cyclist')
    const pace = bikes.reduce((sum, e) => sum + e.speed, 0) / Math.max(1, bikes.length)
    const groups = [
        { label: t('Riding pairs'), list: bikes.filter((e) => e.rider?.companion_id != null && e.id < e.rider.companion_id) },
        { label: t('Across the lane line'), list: bikes.filter((e) => e.rider?.borrowing) },
        { label: t('Queue filtering'), list: bikes.filter((e) => e.rider?.action === 'Filtering') },
        { label: t('Stopped'), list: cars.filter((e) => Math.abs(e.speed) < 0.2) },
    ]
    const average = cars.reduce((n, e) => n + Math.abs(e.speed), 0) / Math.max(1, cars.length)
    return (
        <div className="readings">
            {[
                [t('Tick'), frame.tick],
                [t('Vehicles'), cars.length],
                [t('Pedestrians'), entities.filter((e) => e.kind === 'Pedestrian').length],
                [t('Cyclists'), bikes.length],
                [t('Cycling speed'), (pace * 3.6).toFixed(1) + ' km/h'],
                [t('Slow riders'), bikes.filter((e) => e.speed < 0.2).length],
                [t('Mean speed'), (average * 3.6).toFixed(1) + ' km/h'],
                [t('Active contacts'), active_contacts.length],
            ].map(([k, v]) => (
                <span key={k}>
                    {k}
                    <code>{v}</code>
                </span>
            ))}
            {groups.map(({ label, list }) => (
                <Button
                    key={label}
                    size="xs"
                    variant="secondary"
                    disabled={!list.length}
                    onClick={() => {
                        const id = useUI.getState().entityId
                        const i = list.findIndex((e) => e.id === id || (id != null && e.rider?.companion_id === id))
                        focus(list[(i + 1) % list.length].id)
                    }}
                >
                    {label} · {list.length}
                </Button>
            ))}
        </div>
    )
}
export function Drawer() {
    const { t } = useTranslation()
    const reviewing = useUI((s) => s.reviewing)
    const frame = useFrameInfo()
    useSyncExternalStore(recorder.subscribe, recorder.read)
    useSyncExternalStore(frameBuffer.subscribe, () => (reviewing ? recorder.state().last : -1))
    if (!frame)
        return (
            <div className="drawer flex items-start justify-between p-1">
                <h2>{t('No active session')}</h2>
                <ClosePanel panel="drawer" />
            </div>
        )
    const logs = recorder.logs()
    return (
        <Tabs defaultValue="Replay" className="drawer lab-tabs">
            <div className="flex items-center border-b px-2">
                <TabsList variant="line">
                    {([
                        ['Replay', History],
                        ['Events', ListChecks],
                        ['Telemetry', Activity],
                    ] as const).map(([tab, Icon]) => (
                        <Hint key={tab} label={t(tab)}>
                            <TabsTrigger value={tab} aria-label={t(tab)}>
                                <Icon />
                                <span>
                                    {t(tab)}
                                    {tab === 'Events' && logs.length ? ' · ' + logs.length : ''}
                                </span>
                            </TabsTrigger>
                        </Hint>
                    ))}
                </TabsList>
                <div className="ml-auto flex gap-2 items-center">
                    {reviewing ? (
                        <Button size="xs" onClick={recorder.live}>
                            {t('Return to live')}
                        </Button>
                    ) : (
                        <b className="live-status">{t('Live')}</b>
                    )}
                    <Hint label={t('Export recording') + ' · ' + recordingRange()}>
                        <Button
                            size="xs"
                            variant="ghost"
                            aria-label={t('Export recording')}
                            onClick={recorder.download}
                        >
                            <Download />
                            <span className="export-label">{t('Export recording')}</span>
                        </Button>
                    </Hint>
                    <ClosePanel panel="drawer" />
                </div>
            </div>
            <TabsContent value="Replay">
                <Timeline frame={frame} logs={logs} />
            </TabsContent>
            <TabsContent value="Events">
                <ScrollArea className="h-full">
                    {!logs.length && <p className="p-3">{t('No events recorded')}</p>}
                    {logs.reverse().map((item, i) => (
                        <Button
                            variant="ghost"
                            className="log-row"
                            key={logs.length - i}
                            onClick={() => jump(item)}
                        >
                            <code>{t('Frame number')} #{item.tick}</code>
                            <code title={t('impact' in item ? 'Impact time' : 'Frame time')}>
                                {('impact' in item ? item.impact.time_s : item.sim_time).toFixed(3)}{' '}
                                s
                            </code>
                            <span
                                title={detail(item)}
                                className={
                                    'truncate ' + ('impact' in item ? 'text-destructive' : '')
                                }
                            >
                                {detail(item)}
                            </span>
                        </Button>
                    ))}
                </ScrollArea>
            </TabsContent>
            <TabsContent value="Telemetry">
                <Telemetry frame={frame} />
            </TabsContent>
        </Tabs>
    )
}
