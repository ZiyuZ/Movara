import { setSound } from '@/audio/playback'
import { Slider } from '@/components/ui/slider'
import { HelpTip } from '@/components/ui/help-tip'
import { usePreparation } from '@/store/loading'
import { languagePreference } from '@/i18n/language'
import { useActorFolder, selectActorFolder } from '@/store/actorAssets'
import { notify, report } from '@/store/notices'
import { demo } from '@/wasm/transport'
import { useGamepad } from '@/store/gamepad'
import { useEffect, useRef } from 'react'
import { useTranslation } from 'react-i18next'
import {
    Copy,
    Info,
    Keyboard,
    Monitor,
    Moon,
    RotateCcw,
    Settings2,
    Settings as Gear,
    SlidersHorizontal,
    Sun,
    type LucideIcon,
} from 'lucide-react'
import { Dialog, DialogContent, DialogTitle } from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { Switch } from '@/components/ui/switch'
import { NumberInput } from '@/components/ui/number-input'
import { chooseTheme, useTheme } from '@/store/theme'
import { useBackend, usePreferences } from '@/store/preferences'
import { useUI } from '@/store/uiStore'
import { changeLanguage } from '@/i18n'
import { Hint } from './Actions'

function WeatherCompileProgress() {
    const { t } = useTranslation()
    const weather = usePreparation((s) => s.weather)
    if (!weather) return null
    return (
        <div
            className="setting-progress flex justify-between text-[11px] text-muted-foreground"
            role="status"
        >
            <span>{t(weather.phase)}</span>
            {weather.progress !== undefined && <span className="tabular-nums">{weather.progress}%</span>}
        </div>
    )
}

function Choice<T extends string>({
    label,
    help,
    value,
    options,
    onChange,
}: {
    label: string
    help?: string
    value: T
    options: readonly (readonly [T, string, LucideIcon?])[]
    onChange: (value: T) => void
}) {
    return (
        <div className="setting-row">
            <span className="setting-label">
                {label}
                {help && <HelpTip label={help} />}
            </span>
            <ToggleGroup
                aria-label={label}
                type="single"
                value={value}
                onValueChange={(next) => {
                    const option = options.find(([key]) => key === next)
                    if (option) onChange(option[0])
                }}
            >
                {options.map(([key, text, Icon]) => (
                    <ToggleGroupItem key={key} value={key}>
                        {Icon && <Icon />}
                        {text}
                    </ToggleGroupItem>
                ))}
            </ToggleGroup>
        </div>
    )
}

function ActorFiles() {
    const { t } = useTranslation()
    const picker = useRef<HTMLInputElement>(null)
    const paths = useActorFolder((s) => s.folder?.paths)
    return (
        <div className="setting-row">
            <span className="setting-label">
                {t('Local models')}
                {paths && (
                    <code className="text-[11px] text-muted-foreground">
                        {Number(!!paths.detail) +
                            paths.vehicles.length +
                            paths.two_wheelers.length +
                            paths.pedestrians.length}
                    </code>
                )}
                <HelpTip label={t('Local models hint')} />
            </span>
            <input
                type="file"
                hidden
                webkitdirectory=""
                multiple
                ref={picker}
                onChange={(e) => {
                    const list = e.currentTarget.files
                    if (list?.length) {
                        if (selectActorFolder(list))
                            usePreferences.setState({ modelQuality: 'auto' })
                        else notify('warning', t('No compatible models'))
                    }
                    e.currentTarget.value = ''
                }}
            />
            <Button
                size="xs"
                variant="outline"
                onClick={() =>
                    paths ? useActorFolder.setState({ folder: undefined }) : picker.current?.click()
                }
            >
                {paths ? t('Unload models') : t('Choose model folder')}
            </Button>
        </div>
    )
}

function DiagnosticRow({ label, value }: { label: string; value?: string }) {
    const { t } = useTranslation()
    return (
        <div className="setting-row">
            <span className="setting-label">{label}</span>
            {value ? (
                <Hint label={t('Copy {{name}} ID', { name: label })}>
                    <Button
                        size="xs"
                        variant="ghost"
                        className="h-6 gap-1.5 px-1.5 font-mono text-[11px]"
                        onClick={() =>
                            navigator.clipboard
                                ?.writeText(value)
                                .then(() => notify('success', t('ID copied')))
                                .catch(report)
                        }
                    >
                        <span>{value.slice(0, 8)}</span>
                        <Copy className="size-3" />
                    </Button>
                </Hint>
            ) : (
                <span className="font-mono text-[11px] text-muted-foreground">—</span>
            )}
        </div>
    )
}

export function Settings() {
    const { t } = useTranslation()
    const open = useUI((s) => s.settings)
    const setOpen = (settings: boolean) => useUI.setState({ settings })
    const preference = useTheme((s) => s.preference)
    const pad = useGamepad((s) => s.pad)
    const p = usePreferences()
    const backend = useBackend((s) => s.name)
    const { role, projectId, sessionId, runId, status, mode } = useUI()
    const save = usePreferences.setState
    useEffect(() => {
        function shortcut(e: KeyboardEvent) {
            if ((e.ctrlKey || e.metaKey) && e.code === 'Comma') {
                e.preventDefault()
                if (!e.repeat) useUI.getState().toggle('settings')
            }
        }
        window.addEventListener('keydown', shortcut)
        return () => window.removeEventListener('keydown', shortcut)
    }, [])

    function openShortcuts() {
        useUI.setState({ settings: false, shortcuts: true })
    }

    return (
        <>
            <Hint label={t('Settings') + ' · Ctrl+,'}>
                <Button
                    size="icon-xs"
                    variant="ghost"
                    aria-label={t('Settings')}
                    onClick={() => setOpen(true)}
                >
                    <Gear />
                </Button>
            </Hint>
            <Dialog open={open} onOpenChange={setOpen}>
                <DialogContent className="preferences" aria-describedby={undefined}>
                    <DialogTitle>
                        <Gear /> {t('Settings')}
                    </DialogTitle>
                    <Tabs defaultValue="general" orientation="vertical">
                        <TabsList>
                            {(
                                [
                                    ['general', Settings2, 'General'],
                                    ['view', Monitor, 'Display'],
                                    ['simulation', SlidersHorizontal, 'Simulation'],
                                    ['about', Info, 'Diagnostics & about'],
                                ] as const
                            ).map(([value, Icon, label]) => (
                                <TabsTrigger
                                    key={value}
                                    value={value}
                                    aria-label={t(label)}
                                    title={t(label)}
                                >
                                    <Icon />
                                    <span>{t(label)}</span>
                                </TabsTrigger>
                            ))}
                        </TabsList>

                        <TabsContent value="general">
                            <h4>{t('Appearance')}</h4>
                            <div className="settings-group">
                                <Choice
                                    label={t('Theme')}
                                    value={preference}
                                    options={[
                                        ['system', t('System'), Monitor],
                                        ['light', t('Light'), Sun],
                                        ['dark', t('Dark'), Moon],
                                    ]}
                                    onChange={chooseTheme}
                                />
                                <Choice
                                    label={t('Language')}
                                    value={languagePreference()}
                                    options={[
                                        ['auto', t('Follow browser')],
                                        ['en', 'English'],
                                        ['zh', '简体中文'],
                                    ]}
                                    onChange={changeLanguage}
                                />
                            </div>

                            <h4>{t('Sound')}</h4>
                            <div className="settings-group">
                                <label className="setting-row">
                                    <span className="setting-label">{t('Street sounds')}</span>
                                    <Switch
                                        aria-label={t('Street sounds')}
                                        checked={p.sound}
                                        onCheckedChange={setSound}
                                    />
                                </label>
                                <div className="setting-row">
                                    <span className="setting-label">{t('Volume')}</span>
                                    <div className="flex items-center gap-2.5">
                                        <Slider
                                            className="w-28"
                                            aria-label={t('Volume')}
                                            min={1}
                                            max={100}
                                            value={[p.volume]}
                                            disabled={!p.sound}
                                            onValueChange={([volume]) => save({ volume })}
                                        />
                                        <span className="w-8 text-right font-mono text-[11px] tabular-nums text-muted-foreground">
                                            {p.volume}%
                                        </span>
                                    </div>
                                </div>
                            </div>

                            <h4>{t('Workspace')}</h4>
                            <div className="settings-group">
                                <div className="setting-row">
                                    <span className="setting-label">{t('Panel layout')}</span>
                                    <Button
                                        size="xs"
                                        variant="outline"
                                        onClick={() => {
                                            useUI.getState().resetLayout()
                                            notify('info', t('Panel layout reset'))
                                        }}
                                    >
                                        <RotateCcw />
                                        {t('Reset panel layout')}
                                    </Button>
                                </div>
                                <div className="setting-row">
                                    <span className="setting-label">{t('Keyboard shortcuts')}</span>
                                    <Button size="xs" variant="outline" onClick={openShortcuts}>
                                        <Keyboard />
                                        {t('View shortcuts')}
                                        <kbd className="ml-1 font-mono text-[10px]">?</kbd>
                                    </Button>
                                </div>
                            </div>
                        </TabsContent>

                        <TabsContent value="view">
                            <h4>{t('Renderer')}</h4>
                            <div className="settings-group">
                                <Choice
                                    label={t('Renderer')}
                                    value={p.renderer}
                                    options={[
                                        ['auto', t('Auto (prefer WebGPU)')],
                                        ['webgl', t('WebGL2 (compatibility)')],
                                    ]}
                                    onChange={(renderer) => save({ renderer })}
                                />
                            </div>

                            <h4>{t('3D street')}</h4>
                            <div className="settings-group">
                                <Choice
                                    label={t('Lighting quality')}
                                    value={p.lighting}
                                    options={[
                                        ['performance', t('Performance')],
                                        ['balanced', t('Balanced')],
                                        ['high', t('High')],
                                        ['ultra', t('Ultra')],
                                    ]}
                                    onChange={(lighting) => save({ lighting })}
                                />
                                <div className="setting-stack">
                                    <label className="setting-row">
                                        <span className="setting-label">
                                            {t('Enhanced weather')}
                                            <HelpTip
                                                label={t(
                                                    backend === 'WebGL2'
                                                        ? 'Standard weather on WebGL2'
                                                        : '3D only · Volumetric clouds, shadows and precipitation',
                                                )}
                                            />
                                        </span>
                                        <Switch
                                            aria-label={t('Enhanced weather')}
                                            checked={p.enhancedWeather}
                                            onCheckedChange={(enhancedWeather) =>
                                                save({ enhancedWeather })
                                            }
                                        />
                                    </label>
                                    <WeatherCompileProgress />
                                </div>
                                <label className="setting-row">
                                    <span className="setting-label">
                                        {t('Buildings and vegetation')}
                                    </span>
                                    <Switch
                                        checked={p.city}
                                        onCheckedChange={(city) => save({ city })}
                                    />
                                </label>
                                {p.city && (
                                    <Choice
                                        label={t('Scenery')}
                                        value={p.scenery}
                                        options={[
                                            ['project', t('Project model')],
                                            ['procedural', t('Procedural city')],
                                        ]}
                                        onChange={(scenery) => save({ scenery })}
                                    />
                                )}
                                {p.city && (
                                    <Choice
                                        label={t('Building lights')}
                                        value={p.windows}
                                        options={[
                                            ['auto', t('Automatic')],
                                            ['on', t('Always on')],
                                            ['off', t('Always off')],
                                        ]}
                                        onChange={(windows) => save({ windows })}
                                    />
                                )}
                                <Choice
                                    label={t('3D models')}
                                    value={p.modelQuality}
                                    options={[
                                        ['bundled', t('Bundled')],
                                        ...(!demo ? [['auto', t('Local HD')] as const] : []),
                                        ['geometry', t('Simple geometry')],
                                    ]}
                                    onChange={(modelQuality) => save({ modelQuality })}
                                />
                                {p.modelQuality === 'bundled' && (
                                    <Choice
                                        label={t('Passenger cars')}
                                        value={p.carlaCars ? 'carla' : 'standard'}
                                        options={[
                                            ['standard', t('Standard')],
                                            ['carla', 'CARLA'],
                                        ]}
                                        onChange={(v) => save({ carlaCars: v === 'carla' })}
                                    />
                                )}
                                {p.modelQuality !== 'geometry' && (
                                    <Choice
                                        label={t('Detailed vehicle in focus')}
                                        value={p.detailedVehicle ? p.detailScope : 'off'}
                                        options={[
                                            ['off', t('Always off')],
                                            ['focus', t('Focused vehicle only')],
                                            ['drive', t('Nearby while driving')],
                                            ['nearby', t('Nearby in all views')],
                                        ]}
                                        onChange={(scope) => save({
                                            detailedVehicle: scope !== 'off',
                                            detailScope: scope === 'off' ? p.detailScope : scope,
                                        })}
                                    />
                                )}
                                {!demo && p.modelQuality === 'auto' && <ActorFiles />}
                            </div>

                            <h4 className="flex items-center gap-1.5">
                                {t('Map')}
                                <HelpTip label={t('Street below 220 m · Map above 280 m')} />
                            </h4>
                            <div className="settings-group">
                                {!demo && (
                                    <label className="setting-row">
                                        <span className="setting-label">
                                            {t('Satellite basemap')}
                                            <HelpTip label={t('Show satellite imagery in 2D when available.')} />
                                        </span>
                                        <Switch
                                            checked={p.satellite}
                                            onCheckedChange={(satellite) => save({ satellite })}
                                        />
                                    </label>
                                )}
                                {!demo && (
                                    <label className="setting-row">
                                        <span className="setting-label">
                                            {t('Distant satellite imagery')}
                                            <HelpTip label={t('Blend the project image into distant 3D terrain.')} />
                                        </span>
                                        <Switch
                                            checked={p.satellite3d}
                                            onCheckedChange={(satellite3d) => save({ satellite3d })}
                                        />
                                    </label>
                                )}
                                <label className="setting-row">
                                    <span className="setting-label">
                                        {t('Orthographic by default')}
                                    </span>
                                    <Switch
                                        checked={p.ortho}
                                        onCheckedChange={(ortho) => save({ ortho })}
                                    />
                                </label>
                                <label className="setting-row">
                                    <span className="setting-label">{t('Show scale')}</span>
                                    <Switch
                                        checked={p.scale}
                                        onCheckedChange={(scale) => save({ scale })}
                                    />
                                </label>
                            </div>
                        </TabsContent>

                        <TabsContent value="simulation">
                            <h4>{t('New sessions')}</h4>
                            <div className="settings-group">
                                <Choice
                                    label={t('Clock')}
                                    value={p.clock}
                                    options={[
                                        ['realtime', t('realtime')],
                                        ['lockstep', t('lockstep')],
                                    ]}
                                    onChange={(clock) => save({ clock })}
                                />
                                <label className="setting-row">
                                    <span className="setting-label">{t('Time step')}</span>
                                    <span className="flex items-center gap-1.5">
                                        <NumberInput
                                            label={t('Time step')}
                                            min={1}
                                            max={1000}
                                            value={Math.round(p.dt * 1000)}
                                            set={(ms) => save({ dt: ms / 1000 })}
                                        />
                                        <span className="font-mono text-[11px] text-muted-foreground">
                                            ms
                                        </span>
                                    </span>
                                </label>
                            </div>

                            {!demo && (
                                <>
                                    <h4>{t('Connection')}</h4>
                                    <div className="settings-group">
                                        {(
                                            [
                                                ['observer', 'Read-only observation', undefined],
                                                [
                                                    'critical_driver',
                                                    'Freeze on disconnect',
                                                    'Disconnecting freezes this session.',
                                                ],
                                            ] as const
                                        ).map(([r, label, help]) => (
                                            <label key={r} className="setting-row">
                                                <span className="setting-label">
                                                    {t(label)}
                                                    {help && <HelpTip label={t(help)} />}
                                                </span>
                                                <Switch
                                                    checked={role === r}
                                                    onCheckedChange={(enabled) => {
                                                        const next = enabled ? r : 'controller'
                                                        save({ role: next })
                                                        useUI.setState({ role: next })
                                                    }}
                                                />
                                            </label>
                                        ))}
                                    </div>
                                </>
                            )}

                            <h4>{t('Input & controls')}</h4>
                            <div className="settings-group">
                                <div className="setting-row">
                                    <span className="setting-label">
                                        {t('Gamepad')}
                                        <HelpTip label={t('Pad bindings')} />
                                    </span>
                                    <span className="max-w-[260px] truncate font-mono text-[11px] text-muted-foreground">
                                        {pad?.id ?? t('Disconnected pad')}
                                    </span>
                                </div>
                                <div className="setting-row">
                                    <span className="setting-label">{t('Driving keys')}</span>
                                    <Button size="xs" variant="outline" onClick={openShortcuts}>
                                        <Keyboard />
                                        {t('View shortcuts')}
                                        <kbd className="ml-1 font-mono text-[10px]">?</kbd>
                                    </Button>
                                </div>
                            </div>
                        </TabsContent>

                        <TabsContent value="about">
                            <h4>{t('Current status')}</h4>
                            <div className="settings-group">
                                <div className="setting-row">
                                    <span className="setting-label">{t('Renderer')}</span>
                                    <span className="font-mono text-[11px] text-foreground">
                                        {backend ?? '—'}
                                    </span>
                                </div>
                                <div className="setting-row">
                                    <span className="setting-label">{t('Workspace')}</span>
                                    <span className="text-[11.5px] text-muted-foreground">
                                        {t(mode)} · {t(status)}
                                    </span>
                                </div>
                                <DiagnosticRow label={t('Project')} value={projectId} />
                                <DiagnosticRow label={t('Session')} value={sessionId} />
                                <DiagnosticRow label={t('Run')} value={runId} />
                            </div>

                            <h4>{t('About')}</h4>
                            <div className="settings-group px-3 py-2.5">
                                <div className="flex items-baseline justify-between gap-2 border-b border-border pb-2 mb-2">
                                    <strong className="text-sm">Movara</strong>
                                    <span className="text-[11.5px] text-muted-foreground">
                                        {t('Traffic simulation and driving experiments')}
                                    </span>
                                </div>
                                <div className="divide-y text-[11.5px] [&_a]:underline [&_a]:underline-offset-3">
                                    <div className="space-y-0.5 py-2">
                                        <a
                                            href="https://carla.org/"
                                            target="_blank"
                                            rel="noreferrer"
                                        >
                                            CARLA Team
                                        </a>
                                        {' · '}
                                        <a
                                            href="https://github.com/carla-simulator/carla#licenses"
                                            target="_blank"
                                            rel="noreferrer"
                                        >
                                            CC BY
                                        </a>
                                        {' · '}
                                        <a
                                            href={import.meta.env.BASE_URL + 'assets/carla/CREDITS.md'}
                                            target="_blank"
                                            rel="noreferrer"
                                        >
                                            {t('Models and modifications')}
                                        </a>
                                        <p className="text-[11px]">{t('CARLA adaptations')}</p>
                                    </div>
                                    <div className="space-y-0.5 py-2">
                                        <a
                                            href="https://quaternius.com/packs/universalanimationlibrary.html"
                                            target="_blank"
                                            rel="noreferrer"
                                        >
                                            Quaternius
                                        </a>
                                        {' · KinemIQ · CC0'}
                                        <p className="text-[11px]">{t('Character animations')}</p>
                                    </div>
                                    <div className="space-y-0.5 pt-2">
                                        <a
                                            href={import.meta.env.BASE_URL + 'assets/cc0/CREDITS.md'}
                                            target="_blank"
                                            rel="noreferrer"
                                        >
                                            tevy · Poly Haven · ambientCG
                                        </a>
                                        {' · CC0'}
                                        <p className="text-[11px]">
                                            {t('Vehicles and street materials')}
                                        </p>
                                    </div>
                                </div>
                            </div>
                        </TabsContent>
                    </Tabs>
                </DialogContent>
            </Dialog>
        </>
    )
}
