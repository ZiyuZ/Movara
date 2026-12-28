import { useTranslation } from 'react-i18next'
import type { PlannedFlow } from '@/generated'
import { Choice } from './Fields'
import { models } from './InitialVehicles'
import { ServiceStops } from './ServiceStops'
import { Headsign } from './Headsign'
import type { Editor } from './Workspace'

export function FlowService({
    editor,
    flow,
    edit,
}: {
    editor: Editor
    flow: PlannedFlow
    edit: (delta: Partial<PlannedFlow>) => void
}) {
    const { t } = useTranslation()
    return (
        <>
            <Choice
                label={t('Vehicle model')}
                value={flow.model ?? 'Auto'}
                choices={models}
                display={(value) => t(value)}
                set={(model) =>
                    edit({
                        model: model === 'Auto' ? undefined : model,
                        headsign: model === 'HigerA10' ? flow.headsign : undefined,
                        stops:
                            model === 'HigerA10'
                                ? flow.stops
                                : flow.stops?.map((s) => ({ ...s, next_headsign: undefined })),
                    })
                }
            />
            {flow.model === 'HigerA10' && (
                <Headsign value={flow.headsign} set={(headsign) => edit({ headsign })} />
            )}
            <ServiceStops
                editor={editor}
                bus={flow.model === 'HigerA10'}
                stops={flow.stops}
                update={(points) =>
                    edit(points.length ? { stops: points, policy: 'fixed' } : { stops: undefined })
                }
            />
        </>
    )
}
