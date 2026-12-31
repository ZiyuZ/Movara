import { report } from '@/store/notices'
import { useRef, useState } from 'react'
import { useWeather } from './WeatherPresets'
import { useTranslation } from 'react-i18next'
import { Info } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { LiveEvents } from '@/events/LiveEvents'
import { useWritable } from '@/shell/Interventions'
import type { WorkspaceData } from '@/shell/useWorkspace'
import { WeatherFields, WalkingFields } from '@/traffic/Fields'
import type { EnvironmentState, Frame } from '@/generated'
import { useUI } from '@/store/uiStore'
import { recorder } from '@/store/recorder'
import '@/traffic/traffic.css'

export function ScenarioPanel({
    data,
    frame,
    panel,
}: {
    data: WorkspaceData
    frame: Frame
    panel: string
}) {
    const { t } = useTranslation()
    const writable = useWritable()
    const { reviewing, role, faulted } = useUI()
    const query = useWeather(frame.project_id)
    const weather = query.data
    if (!weather) return <p className="p-3">{query.isError ? t('Request failed') : t('Loading')}</p>

    const lockBanner = !writable && (
        <div className="readonly-banner" role="status">
            <Info className="size-3.5 shrink-0 text-primary" />
            <span className="flex-1">
                {t(
                    reviewing
                        ? 'Replay read-only notice'
                        : role === 'observer'
                          ? 'Observer read-only notice'
                          : faulted
                            ? 'Faulted read-only notice'
                            : 'Observer read-only notice',
                )}
            </span>
            {reviewing && (
                <Button size="xs" variant="outline" onClick={recorder.live}>
                    {t('Return to live')}
                </Button>
            )}
        </div>
    )

    return (
        <div className="traffic-fields">
            {lockBanner}
            {panel === 'Pedestrians' ? (
                <fieldset disabled={!writable} inert={!writable}>
                    <LiveWalking key={frame.run_id} data={data} frame={frame} />
                </fieldset>
            ) : panel === 'Events' ? (
                <LiveEvents key={frame.run_id} {...{ weather, frame, writable, data }} />
            ) : (
                <fieldset disabled={!writable} inert={!writable}>
                    <h4>{t('Weather presets')}</h4>
                    <LiveWeather
                        key={frame.run_id + String(writable)}
                        frame={frame}
                        weather={weather}
                        data={data}
                    />
                </fieldset>
            )}
        </div>
    )
}

function LiveWalking({ data, frame }: { data: WorkspaceData; frame: Frame }) {
    const { t } = useTranslation()
    const [preview, show] = useState<{
        policy: Frame['snapshot']['walking_policy']
        version: number
    }>()
    const policy =
        preview && preview.version > frame.snapshot.state_version
            ? preview.policy
            : frame.snapshot.walking_policy
    const seq = useRef(0)
    async function patch(change: Partial<typeof policy>) {
        const id = ++seq.current
        const next = { ...policy, ...change }
        show({ policy: next, version: Infinity })
        try {
            const ack = await data.client.submit({ SetWalkingPolicy: { policy: next } })
            if (id === seq.current)
                show({ policy: ack.snapshot.walking_policy, version: ack.snapshot.state_version })
        } catch (error) {
            if (id === seq.current) {
                show(undefined)
                report(error)
            }
        }
    }
    return (
        <WalkingFields
            hasPlaza={!!data.network.data?.plaza_walks?.length}
            policy={policy}
            patch={patch}
            note={t('Session policy note')}
        />
    )
}

// The inspector samples snapshots at low frequency. Keep the last write visible until
// its acknowledged version has reached the inspector, even while the clock is paused.
function LiveWeather({
    frame,
    weather,
    data,
}: {
    frame: Frame
    weather: Record<string, EnvironmentState>
    data: WorkspaceData
}) {
    const pending = useRef<EnvironmentState | null>(null)
    const [preview, show] = useState<{ env: EnvironmentState; version: number }>()
    const env =
        preview && preview.version > frame.snapshot.state_version
            ? preview.env
            : frame.snapshot.environment
    async function change(patch: Partial<EnvironmentState>) {
        const next = { ...(pending.current ?? env), ...patch }
        pending.current = next
        show({ env: next, version: Infinity })
        try {
            const ack = await data.client.submit({ SetEnvironment: { environment: next } })
            if (pending.current === next)
                show({ env: ack.snapshot.environment, version: ack.snapshot.state_version })
        } catch (error) {
            if (pending.current === next) {
                show(undefined)
                report(error)
            }
        } finally {
            if (pending.current === next) pending.current = null
        }
    }
    return <WeatherFields env={env} weather={weather} sky={change} />
}
