import { useTranslation } from 'react-i18next'
import { lazy, Suspense, useMemo } from 'react'
import { Canvas } from '@react-three/fiber'
import type { NetworkView } from '@/generated'
import { toThree } from '@/lib/coords'
import { useCamera } from '@/store/camera'
import { surfaces } from './surfaces'
import { Junctions } from './signals'
import { CameraRig } from './CameraRig'
import { Map2DLayer } from './Map2DLayer'

const Street3DLayer = lazy(() => import('./Street3DLayer'))
function Network({ view }: { view: NetworkView }) {
    const street = useCamera((s) => s.street)
    const center = useMemo(
        () => toThree(view.bounds_min).lerp(toThree(view.bounds_max), 0.5),
        [view],
    )
    const layers = useMemo(() => surfaces(view, center), [view, center])
    const props = { center, view, layers }
    const map = <Map2DLayer {...props} />
    return (
        <>
            <CameraRig view={view} center={center} />
            <Junctions view={view} center={center} />
            <Suspense fallback={map}>{street ? <Street3DLayer {...props} /> : map}</Suspense>
        </>
    )
}
export default function NetworkCanvas({ view }: { view?: NetworkView }) {
    const { t } = useTranslation()
    return (
        <Canvas
            dpr={[1, 1.6]}
            frameloop={view ? 'always' : 'demand'}
            onContextMenu={(e) => e.preventDefault()}
            fallback={<p>{t('WebGL 2 is unavailable')}</p>}
        >
            {view && <Network view={view} />}
        </Canvas>
    )
}
