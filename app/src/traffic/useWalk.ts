import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { previewWalk } from '@/api/http'
import type { Location, PlannedWalk, TrafficVersion } from '@/generated'

type Draft = Omit<PlannedWalk, 'start'> & { start?: Location }
type Endpoint = 'start' | 'destination'
type Edit = {
    original?: PlannedWalk
    version: TrafficVersion
    draft: Draft
    picking?: Endpoint
}
export function useWalk(id: string) {
    const [edit, set] = useState<Edit>()
    const draft = edit?.draft
    const start = draft?.start
    const dest = draft?.destination
    const preview = useQuery({
        queryKey: [
            'walk-preview',
            id,
            edit?.version.revision,
            start,
            dest,
            draft?.pickup,
            draft?.dropoff,
            draft?.bus_service,
        ],
        enabled: !!start && !!dest,
        queryFn: () => {
            if (!start || !dest) throw new Error('Missing walking endpoints')
            // Pace and departure times have no effect on the static route.
            return previewWalk(id, {
                name: 'preview',
                start,
                destination: dest,
                pickup: draft?.pickup,
                dropoff: draft?.dropoff,
                bus_service: draft?.pickup || draft?.dropoff ? draft.bus_service : undefined,
                pace: 'Auto',
                speed_mps: null,
                schedule: null,
            })
        },
        retry: false,
        staleTime: Infinity,
    })
    function change(patch: Partial<Draft>) {
        set((current) => current && { ...current, draft: { ...current.draft, ...patch } })
    }
    function pick(point: Location) {
        set((current) =>
            current?.picking
                ? {
                      ...current,
                      draft: { ...current.draft, [current.picking]: point },
                      picking:
                          current.picking === 'start' && !current.draft.destination
                              ? 'destination'
                              : undefined,
                  }
                : current,
        )
    }
    return {
        edit,
        dirty: edit?.draft !== edit?.original,
        preview,
        change,
        pick,
        choose: (picking: Endpoint) => set((current) => current && { ...current, picking }),
        begin: (version: TrafficVersion, name: string, walk?: PlannedWalk) =>
            set({
                original: walk,
                version,
                draft: walk ?? {
                    name,
                    destination: null,
                    pace: 'Auto',
                    speed_mps: null,
                    schedule: null,
                },
                picking: walk ? undefined : 'start',
            }),
        reset: () => set(undefined),
    }
}
