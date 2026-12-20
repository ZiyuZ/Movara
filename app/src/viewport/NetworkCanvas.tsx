import { RoadOverlay } from '@/road/Overlay'
import type { RoadEditor } from '@/road/useRoad'
import { useLevelTransition } from './transition'
import { Crossings } from './Crossings'
import { Preview } from './Preview'
import { useTranslation } from 'react-i18next'
import { lazy, useState, Suspense, useMemo, useLayoutEffect, type RefObject } from 'react'

import { Canvas } from '@react-three/fiber'
import type { NetworkView, Vec3 } from '@/generated'
import { toThree } from '@/lib/coords'
import { useUI } from '@/store/uiStore'
import { useCamera } from '@/store/camera'
import { surfaces } from './surfaces'
import { Junctions } from './signals'
import { CameraRig, makePerspective } from './CameraRig'
import { Map2DLayer } from './Map2DLayer'

const Street3DLayer = lazy(() => import('./Street3DLayer'))
function Presented({ level, street }: { level: RefObject<boolean>; street: boolean }) {
    useLayoutEffect(() => {
        level.current = street
    }, [level, street])
    return null
}
function Network({
    view,
    points,
    editor,
}: {
    editor?: RoadEditor
    view: NetworkView
    points?: Vec3[]
}) {
    const { pending, presented } = useLevelTransition()
    const street = useCamera((s) => s.street)
    const center = useMemo(() => toThree(view.bounds_min).lerp(toThree(view.bounds_max), 0.5), [])
    const layers = useMemo(() => surfaces(view, center), [view, center])
    const camera = useMemo(makePerspective, [])
    const [warm, retain] = useState(false)
    useLayoutEffect(() => {
        if (street) retain(true)
    }, [street])
    const props = { center, view, layers }

    return (
        <>
            <CameraRig perspective={camera} transition={pending} view={view} center={center} />
            {editor?.state && <RoadOverlay editor={editor} center={center} />}
            <Crossings view={view} center={center} />
            {points?.length ? <Preview points={points} center={center} /> : null}
            <Junctions view={view} center={center} />
            <Suspense fallback={<Map2DLayer {...props} active />}>
                {(street || warm) && <Street3DLayer {...props} camera={camera} active={street} />}
                <Map2DLayer {...props} active={!street} />
                <Presented street={street} level={presented} />
            </Suspense>
        </>
    )
}
export default function NetworkCanvas({
    view,
    points,
    editor,
}: {
    editor?: RoadEditor
    view?: NetworkView
    points?: Vec3[]
}) {
    const { t } = useTranslation()
    const project = useUI((s) => s.projectId)
    return (
        <Canvas
            dpr={[1, 1.6]}
            frameloop={view ? 'always' : 'demand'}
            onContextMenu={(e) => e.preventDefault()}
            fallback={<p>{t('WebGL 2 is unavailable')}</p>}
        >
            {view && <Network key={project} editor={editor} view={view} points={points} />}
        </Canvas>
    )
}
