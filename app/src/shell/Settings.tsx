import { setSound } from '@/audio/playback'
import { Slider } from '@/components/ui/slider'
import { usePreparation } from '@/store/loading'
import { languagePreference } from '@/i18n/language'
import { DrivingKeys } from './DrivingKeys'
import { useActorFolder, selectActorFolder } from '@/store/actorAssets'
import { notify } from '@/store/notices'
import { demo } from '@/wasm/transport'
import { useGamepad } from '@/store/gamepad'
import { useEffect, useRef } from 'react'
import { useTranslation } from 'react-i18next'
import { Settings2, Settings as Gear, Info, Monitor, Moon, Sun, SlidersHorizontal, type LucideIcon } from 'lucide-react'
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

function WeatherStatus() {
    const { t } = useTranslation()
    const weather = usePreparation((s) => s.weather)
    const backend = useBackend((s) => s.name)
    return (
        <span className="block text-xs text-muted-foreground" role="status">
            {weather ? (
                <>
                    {t(weather.phase)} · <span className="font-mono">{weather.progress}%</span>
                    <span
                        className="mt-0.5 block h-0.5 overflow-hidden bg-muted"
                        role="progressbar"
                        aria-label={t(weather.phase)}
                        aria-valuenow={weather.progress}
                    >
                        <span
                            className="block h-full origin-left bg-primary transition-transform"
                            style={{ transform: `scaleX(${weather.progress / 100})` }}
                        />
                    </span>
                </>
            ) : backend === 'WebGL2' ? (
                t('Standard weather on WebGL2')
            ) : (
                t('3D only · Volumetric clouds, shadows and precipitation')
            )}
        </span>
    )
}

function Choice<T extends string>({
    label,
    value,
    options,
    onChange,
}: {
    label: string
    value: T
    options: readonly (readonly [T, string, LucideIcon?])[]
    onChange: (value: T) => void
}) {
    return (
        <div className="setting-row">
            {label}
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
            <Hint label={t('Local models hint')}>
                <span>
                    {t('Local models')}
                    {paths &&
                        ' · ' +
                            (Number(!!paths.detail) +
                                paths.vehicles.length +
                                paths.two_wheelers.length +
                                paths.pedestrians.length)}
                </span>
            </Hint>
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

export function Settings() {
    const { t } = useTranslation()
    const open = useUI((s) => s.settings)
    const setOpen = (settings: boolean) => useUI.setState({ settings })
    const preference = useTheme((s) => s.preference)
    const pad = useGamepad((s) => s.pad)
    const p = usePreferences()
    const backend = useBackend((s) => s.name)
    const role = useUI((s) => s.role)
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
                    <DialogTitle><Gear /> {t('Settings')}</DialogTitle>
                    <Tabs defaultValue="general" orientation="vertical">
                        <TabsList>
                            {([
                                ['general', Settings2, 'General'],
                                ['view', Monitor, 'Display'],
                                ['simulation', SlidersHorizontal, 'Simulation & experiments'],
                                ['about', Info, 'About'],
                            ] as const).map(([value, Icon, label]) => (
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
                        <TabsContent value="about">
                            <div className="mt-3 mb-4 border-b pb-3">
                                <strong className="text-base">Movara</strong>
                                <p>{t('Traffic simulation and driving experiments')}</p>
                            </div>
                            <h4>{t('Model credits')}</h4>
                            <div className="divide-y text-xs [&_a]:underline [&_a]:underline-offset-3">
                                <div className="space-y-1 py-3">
                                    <a href="https://carla.org/" target="_blank" rel="noreferrer">CARLA Team</a>
                                    {' · '}
                                    <a href="https://github.com/carla-simulator/carla#licenses" target="_blank" rel="noreferrer">CC BY</a>
                                    <p>{t('CARLA adaptations')}</p>
                                    <a href={import.meta.env.BASE_URL + 'assets/carla/CREDITS.md'} target="_blank" rel="noreferrer">{t('Models and modifications')}</a>
                                </div>
                                <div className="space-y-1 py-3">
                                    <a href="https://quaternius.com/packs/universalanimationlibrary.html" target="_blank" rel="noreferrer">Quaternius</a>
                                    {' · KinemIQ · CC0'}
                                    <p>{t('Character animations')}</p>
                                </div>
                                <div className="space-y-1 py-3">
                                    <a href={import.meta.env.BASE_URL + 'assets/cc0/CREDITS.md'} target="_blank" rel="noreferrer">tevy · Poly Haven · ambientCG</a>
                                    {' · CC0'}
                                    <p>{t('Vehicles and street materials')}</p>
                                </div>
                            </div>
                        </TabsContent>
                        <TabsContent value="general">
                            <h4>{t('Appearance')}</h4>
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
                            <h4>{t('Sound')}</h4>
                            <label className="setting-row">
                                {t('Street sounds')}
                                <Switch
                                    aria-label={t('Street sounds')}
                                    checked={p.sound}
                                    onCheckedChange={setSound}
                                />
                            </label>
                            <div className="setting-row">
                                {t('Volume')}
                                <div className="flex items-center gap-3">
                                    <Slider
                                        className="w-32"
                                        aria-label={t('Volume')}
                                        min={1}
                                        max={100}
                                        value={[p.volume]}
                                        disabled={!p.sound}
                                        onValueChange={([volume]) => save({ volume })}
                                    />
                                    <span className="w-9 text-right font-mono">{p.volume}%</span>
                                </div>
                            </div>
                        </TabsContent>
                        <TabsContent value="view">
                            <Choice
                                label={[t('Renderer'), backend].filter(Boolean).join(' · ')}
                                value={p.renderer}
                                options={[
                                    ['auto', t('Auto (prefer WebGPU)')],
                                    ['webgl', t('WebGL2 (compatibility)')],
                                ]}
                                onChange={(renderer) => save({ renderer })}
                            />
                            <h4>{t('3D street')}</h4>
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
                            <label className="setting-row">
                                <span>
                                    {t('Enhanced weather')}
                                    <WeatherStatus />
                                </span>
                                <Switch
                                    aria-label={t('Enhanced weather')}
                                    checked={p.enhancedWeather}
                                    onCheckedChange={(enhancedWeather) => save({ enhancedWeather })}
                                />
                            </label>
                            <label className="setting-row">
                                {t('Buildings and vegetation')}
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
                            {p.modelQuality === 'bundled' && !p.carlaCars && (
                                <label className="setting-row">
                                    {t('Detailed vehicle in focus')}
                                    <Switch
                                        checked={p.detailedVehicle}
                                        onCheckedChange={(detailedVehicle) => save({ detailedVehicle })}
                                    />
                                </label>
                            )}
                            {!demo && p.modelQuality === 'auto' && <ActorFiles />}
                            <h4>{t('Map')}</h4>
                            <label className="setting-row">
                                {t('Orthographic by default')}
                                <Switch
                                    checked={p.ortho}
                                    onCheckedChange={(ortho) => save({ ortho })}
                                />
                            </label>
                            <label className="setting-row">
                                {t('Show scale')}
                                <Switch
                                    checked={p.scale}
                                    onCheckedChange={(scale) => save({ scale })}
                                />
                            </label>
                            <h4>{t('Auto')}</h4>
                            <p>{t('Street below 220 m · Map above 280 m')}</p>
                        </TabsContent>
                        <TabsContent value="simulation">
                            <h4>{t('New sessions')}</h4>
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
                                {t('Time step')}
                                <span className="flex items-center gap-2">
                                    <NumberInput
                                        label={t('Time step')}
                                        min={1}
                                        max={1000}
                                        value={Math.round(p.dt * 1000)}
                                        set={(ms) => save({ dt: ms / 1000 })}
                                    />
                                    ms
                                </span>
                            </label>
                            {!demo && (
                                <>
                                    <h4>{t('Connection')}</h4>
                                    {(['critical_driver', 'observer'] as const).map((r) => (
                                        <label key={r} className="setting-row">
                                            {r === 'observer'
                                                ? t('Read-only observation')
                                                : t('Freeze on disconnect')}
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
                                    {role === 'critical_driver' && (
                                        <p>{t('Disconnecting freezes this session.')}</p>
                                    )}
                                </>
                            )}
                            <h4>
                                {t('Gamepad')} · {pad?.id ?? t('Disconnected pad')}
                            </h4>
                            <p>{t('Pad bindings')}</p>
                            <h4>{t('Driving keys')}</h4>
                            <DrivingKeys />
                        </TabsContent>
                    </Tabs>
                </DialogContent>
            </Dialog>
        </>
    )
}
