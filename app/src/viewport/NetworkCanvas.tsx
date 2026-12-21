import { startLoading } from '@/store/loading'
import { PCFShadowMap } from 'three'
import { useBackend, usePreferences } from '@/store/preferences'
import { WebGPURenderer } from 'three/webgpu'
import { toast } from 'sonner'
import { RoadOverlay } from '@/road/Overlay'
import type { RoadEditor } from '@/road/useRoad'
import { useLevelTransition } from './transition'
import { Crossings } from './Crossings'
import { LabelLayer } from './Labels'
import { Preview } from './Preview'
import { useTranslation } from 'react-i18next'
import {
    Component,
    type ReactNode,
    lazy,
    useState,
    Suspense,
    useMemo,
    useLayoutEffect,
    type RefObject,
} from 'react'

import { Canvas } from '@react-three/fiber'
import type { NetworkView, Vec3 } from '@/generated'
import { toThree } from '@/lib/coords'
import { useUI } from '@/store/uiStore'
import { useCamera } from '@/store/camera'
import { surfaces } from './surfaces'
import { Junctions } from './signals'
import { CameraRig, cameraBookmark, makePerspective } from './CameraRig'
import { Map2DLayer } from './Map2DLayer'

const Street3DLayer = lazy(async () => {
    const progress = startLoading('Loading street scene')
    try {
        return await import('./Street3DLayer')
    } finally {
        progress.finish()
    }
})
function Presented({ level, street }: { level: RefObject<boolean>; street: boolean }) {
    useLayoutEffect(() => {
        level.current = street
    }, [level, street])
    return null
}
class InitFailure extends Error {}
type RendererState = { error?: Error; fallback: boolean }
type RendererProps = {
    children: (forceWebGL: boolean, onLoss: () => void) => ReactNode
    compatibility: boolean
    unavailable: string
}

// A failed adapter may have claimed the canvas. Retry with a fresh canvas only for init errors.
class RendererBoundary extends Component<RendererProps, RendererState> {
    state: RendererState = { fallback: this.props.compatibility }
    useCompatibility = () => this.setState({ error: undefined, fallback: true })
    static getDerivedStateFromError(error: Error) {
        return { error }
    }
    render() {
        const { error } = this.state
        if (error && !(error instanceof InitFailure)) throw error
        if (error)
            return (
                <p role="alert">
                    {this.props.unavailable} · {error.message}
                </p>
            )
        return this.props.children(this.state.fallback, this.useCompatibility)
    }
    componentDidCatch(error: Error) {
        if (error instanceof InitFailure && !this.state.fallback) this.useCompatibility()
    }
}

function Network({
    bookmark,
    view,
    points,
    editor,
}: {
    editor?: RoadEditor
    bookmark: ReturnType<typeof cameraBookmark>
    view: NetworkView
    points?: Vec3[]
}) {
    const { pending, presented } = useLevelTransition()
    const street = useCamera((s) => s.street)
    const center = useMemo(
        () => bookmark.origin ?? toThree(view.bounds_min).lerp(toThree(view.bounds_max), 0.5),
        [bookmark],
    )
    useLayoutEffect(() => {
        bookmark.origin = center
    }, [bookmark, center])
    const layers = useMemo(() => surfaces(view, center), [view, center])
    const camera = useMemo(makePerspective, [])
    const [warm, retain] = useState(false)
    useLayoutEffect(() => {
        if (street) retain(true)
    }, [street])
    const props = { center, view, layers }

    return (
        <>
            <CameraRig
                bookmark={bookmark}
                perspective={camera}
                transition={pending}
                view={view}
                center={center}
            />
            <Crossings view={view} center={center} />
            {(editor?.state || !!points?.length) && (
                <LabelLayer>
                    {editor?.state && <RoadOverlay editor={editor} center={center} />}
                    {points?.length ? <Preview points={points} center={center} /> : null}
                </LabelLayer>
            )}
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
    const street = useCamera((s) => s.street)
    const dpr = usePreferences(
        (s) => ({ performance: 1, balanced: 1.25, high: 1.5, ultra: 2 })[s.lighting],
    )
    const mode = usePreferences((s) => s.renderer)
    const bookmark = useMemo(cameraBookmark, [project])
    useLayoutEffect(() => () => useBackend.setState({ name: undefined }), [mode])
    return (
        <RendererBoundary
            key={mode}
            compatibility={mode === 'webgl'}
            unavailable={t('WebGL 2 is unavailable')}
        >
            {(forceWebGL, onLoss) => (
                <Canvas
                    key={forceWebGL ? 'webgl' : 'auto'}
                    gl={async ({ canvas }) => {
                        if (!(canvas instanceof HTMLCanvasElement))
                            throw new Error('Canvas unavailable')
                        const progress = startLoading('Initializing renderer')
                        try {
                            const renderer = new WebGPURenderer({
                                canvas,
                                forceWebGL,
                                antialias: true,
                            })
                            await renderer.init()
                            return renderer
                        } catch (cause) {
                            throw new InitFailure(String(cause), { cause })
                        } finally {
                            progress.finish()
                        }
                    }}
                    onCreated={({ gl }) => {
                        if (!(gl instanceof WebGPURenderer)) return
                        const gpu = 'isWebGPUBackend' in gl.backend && gl.backend.isWebGPUBackend
                        if (gpu) gl.onDeviceLost = onLoss
                        useBackend.setState({ name: gpu ? 'WebGPU' : 'WebGL2' })
                        if (!gpu && mode === 'auto')
                            toast.info(t('WebGPU unavailable. Using WebGL2.'))
                    }}
                    shadows={{ enabled: false, type: PCFShadowMap }}
                    dpr={[1, street ? dpr : 1.6]}
                    frameloop={view ? 'always' : 'demand'}
                    onContextMenu={(e) => e.preventDefault()}
                    fallback={<p>{t('WebGL 2 is unavailable')}</p>}
                >
                    {view && (
                        <Network
                            bookmark={bookmark}
                            key={project}
                            editor={editor}
                            view={view}
                            points={points}
                        />
                    )}
                </Canvas>
            )}
        </RendererBoundary>
    )
}
