import type { ProjectModel } from '@/api/modelFiles'
import { ReferenceLayer } from '@/road/ReferenceLayer'
import type { ProjectMap } from '@/lib/orthophoto'
import { BoardSymbols } from '@/road/SpeedBoards'
import { LanePins } from '@/road/LanePins'
import { EventOverlay } from './EventOverlay'
import { usePlacement } from '@/events/placement'
import { WalkOverlay, type WalkOverlayProps } from './WalkOverlay'
import { i18n } from '@/i18n'
import { notify } from '@/store/notices'
import { reportPreparation, startLoading, usePreparation } from '@/store/loading'
import { PCFShadowMap } from 'three'
import { useBackend, usePreferences } from '@/store/preferences'
import { WebGPURenderer } from 'three/webgpu'
import { RoadOverlay } from '@/road/Overlay'
import type { RoadEditor } from '@/road/useRoad'
import { useLevelTransition } from './transition'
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
    useCallback,
} from 'react'

import { mountViewport } from '@/store/viewport'
import { Canvas, useThree, events as pointerEvents } from '@react-three/fiber'
import type { NetworkView, Vec3 } from '@/generated'
import { toThree } from '@/lib/coords'
import { useUI } from '@/store/uiStore'
import { useCamera } from '@/store/camera'
import { surfaces } from './surfaces'
import { RoadText } from './RoadText'
import { Junctions } from './signals'
import { TurnOverlay } from '@/road/TurnOverlay'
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
const participants = new Set(
    ['vehicle', 'outline', 'heading', 'dot', 'rim', 'halo', 'hazard'].map((n) => 'map-' + n),
)
const mapEvents: typeof pointerEvents = (store) => ({
    ...pointerEvents(store),
    filter(hits) {
        // A click through a draft must not select a junction and discard the edit.
        const placement = usePlacement.getState()
        if (placement.picking || (placement.dirty && useUI.getState().mode === 'traffic')) return []
        if (!useCamera.getState().street)
            hits.sort(
                (a, b) =>
                    Number(participants.has(b.object.name)) -
                    Number(participants.has(a.object.name)),
            )
        return hits
    },
})
class InitFailure extends Error {}
type RendererState = { error?: Error; fallback: boolean }
type RendererProps = {
    children: (
        forceWebGL: boolean,
        monitor: (gl: WebGPURenderer) => void,
        onLoss: () => void,
    ) => ReactNode
    compatibility: boolean
    unavailable: string
}

function gpuError(error: unknown) {
    return /WebGPU|GPUDevice|GPUValidationError|GPUOutOfMemoryError|popErrorScope|createBuffer|GPUBuffer|GPUInternalError|GPUPipelineError/i.test(
        String(error),
    )
}

// Only the WebGPU canvas may trigger recovery. Its device can outlive the React tree.
class RendererBoundary extends Component<RendererProps, RendererState> {
    state: RendererState = { fallback: this.props.compatibility }
    private retired = false
    private stop?: () => void
    useCompatibility = () => {
        if (this.retired || this.state.fallback) return
        this.retired = true
        this.stop?.()
        notify('warning', i18n.t('WebGPU runtime fallback'))
        this.setState({ error: undefined, fallback: true })
    }
    monitor = (renderer: WebGPURenderer) => {
        if (this.retired || this.state.fallback) return
        const backend = renderer.backend
        const device = 'device' in backend ? backend.device : undefined
        const abort = new AbortController()
        const options = { signal: abort.signal }
        const recover = this.useCompatibility
        renderer.onDeviceLost = recover
        // Three reports the same device error via onError and uncapturederror.
        renderer.onError = (error) => {
            if (!this.retired) console.warn('WebGPU renderer failed', error)
            recover()
        }
        const render = renderer.render.bind(renderer)
        renderer.render = (scene, camera) => {
            try {
                render(scene, camera)
            } catch (error) {
                if (!gpuError(error)) throw error
                recover()
            }
        }
        if (device instanceof EventTarget)
            device.addEventListener('uncapturederror', recover, options)
        window.addEventListener(
            'error',
            (e) => {
                if (gpuError(e.error ?? e.message)) {
                    e.preventDefault()
                    recover()
                }
            },
            options,
        )
        window.addEventListener(
            'unhandledrejection',
            (e) => {
                if (gpuError(e.reason)) {
                    e.preventDefault()
                    recover()
                }
            },
            options,
        )
        this.stop = () => abort.abort()
    }
    componentWillUnmount() {
        this.retired = true
        this.stop?.()
    }
    componentDidCatch(error: Error) {
        if (gpuError(error) || error instanceof InitFailure) this.useCompatibility()
    }
    static getDerivedStateFromError(error: Error) {
        return { error }
    }
    render() {
        const { error } = this.state
        if (error && !(error instanceof InitFailure) && !gpuError(error)) throw error
        if (error)
            return (
                <p role="alert">
                    {this.props.unavailable} · {error.message}
                </p>
            )
        return this.props.children(this.state.fallback, this.monitor, this.useCompatibility)
    }
}

function Network({
    bookmark,
    view,
    projectModel,
    aerial,
    points,
    walk,
    editor,
}: {
    projectModel?: ProjectModel
    aerial?: ProjectMap
    editor?: RoadEditor
    bookmark: ReturnType<typeof cameraBookmark>
    view: NetworkView
    points?: Vec3[]
    walk?: WalkOverlayProps
}) {
    const placing = usePlacement((s) => !!s.event)
    const mapImage = usePreferences((s) => s.satellite)
    const streetImage = usePreferences((s) => s.satellite3d)
    const street = useCamera((s) => s.street)
    const preload = usePreparation((s) => s.preload)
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
    const [presented, markPresented] = useState(false)
    const onReady = useCallback(() => {
        reportPreparation('Rendering first frame')
        retain(true)
    }, [])
    const ortho = useCamera((s) => s.view === 'ortho')
    const transition = useLevelTransition(street && presented)
    // Run a real street frame under the opaque map before either camera or fade moves.
    const active = (transition.active || (street && warm)) && !ortho
    const amount = transition.amount
    const onPresented = useCallback(() => markPresented(true), [])
    const lens = useThree((s) => s.camera)
    const canvas = useThree((s) => s.gl.domElement)
    useLayoutEffect(
        () =>
            mountViewport({
                lens,
                canvas,
                network: view,
                center,
                camera: bookmark,
                transition: amount,
            }),
        [lens, canvas, view, center, bookmark, amount],
    )
    const requested = street || preload
    useLayoutEffect(() => {
        if (!requested || warm) return
        reportPreparation('Loading street scene')
    }, [requested, warm])
    useLayoutEffect(() => {
        usePreparation.setState({ active: street && !presented })
        return () => usePreparation.setState({ active: false })
    }, [street, presented])
    useLayoutEffect(() => {
        if (street) return () => usePreparation.setState({ switching: undefined })
    }, [street])
    const props = { center, view, layers }

    return (
        <>
            <CameraRig
                warm={presented}
                bookmark={bookmark}
                perspective={camera}
                view={view}
                center={center}
            />
            {(editor?.state || placing || walk || !!points?.length) && (
                <LabelLayer>
                    {editor?.state && !street && <BoardSymbols view={view} center={center} />}
                    {editor?.state && <RoadOverlay editor={editor} center={center} />}
                    {editor?.junction && editor.linkStart !== undefined && (
                        <LanePins editor={editor} junction={editor.junction} center={center} />
                    )}
                    {placing && <EventOverlay center={center} />}
                    {walk && <WalkOverlay {...walk} view={view} center={center} />}
                    {points?.length ? <Preview points={points} center={center} /> : null}
                </LabelLayer>
            )}
            <Junctions view={view} center={center} highlight={!editor?.curve} />
            <TurnOverlay center={center} />
            {editor?.reference && (
                <ReferenceLayer
                    layer={editor.reference}
                    street={street}
                    center={center}
                    z={view.bounds_min.z}
                />
            )}
            <RoadText view={view} center={center} />
            <Map2DLayer {...props} active={!active} amount={amount} aerial={mapImage ? aerial : undefined} />
            <Suspense fallback={null}>
                {(requested || warm) && (
                    <Street3DLayer
                        {...props}
                        aerial={streetImage ? aerial : undefined}
                        bookmark={bookmark}
                        projectModel={projectModel}
                        camera={camera}
                        active={active}
                        amount={amount}
                        onReady={onReady}
                        onPresented={presented ? undefined : onPresented}
                    />
                )}
            </Suspense>
        </>
    )
}
export default function NetworkCanvas({
    view,
    projectModel,
    aerial,
    points,
    walk,
    editor,
}: {
    projectModel?: ProjectModel
    aerial?: ProjectMap
    editor?: RoadEditor
    view?: NetworkView
    points?: Vec3[]
    walk?: WalkOverlayProps
}) {
    const { t } = useTranslation()
    const project = useUI((s) => s.projectId)
    const dpr = usePreferences(
        (s) => ({ performance: 1, balanced: 1.25, high: 1.5, ultra: 2 })[s.lighting],
    )
    const mode = usePreferences((s) => s.renderer)
    const bookmark = useMemo(cameraBookmark, [project])
    useLayoutEffect(
        () => () => useBackend.setState({ name: undefined, recover: undefined }),
        [mode],
    )
    return (
        <RendererBoundary
            key={mode}
            compatibility={mode === 'webgl'}
            unavailable={t('WebGL 2 is unavailable')}
        >
            {(forceWebGL, monitor, onLoss) => (
                <Canvas
                    events={mapEvents}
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
                            if (!forceWebGL) onLoss()
                            throw new InitFailure(String(cause), { cause })
                        } finally {
                            progress.finish()
                        }
                    }}
                    onCreated={({ gl }) => {
                        if (!(gl instanceof WebGPURenderer)) return
                        const gpu = 'isWebGPUBackend' in gl.backend && gl.backend.isWebGPUBackend
                        if (gpu) monitor(gl)
                        useBackend.setState({
                            name: gpu ? 'WebGPU' : 'WebGL2',
                            recover: gpu ? onLoss : undefined,
                        })
                        if (!gpu && mode === 'auto' && !forceWebGL)
                            notify('info', t('WebGPU unavailable. Using WebGL2.'))
                    }}
                    shadows={{ enabled: false, type: PCFShadowMap }}
                    dpr={[1, dpr]}
                    frameloop={view ? 'always' : 'demand'}
                    onContextMenu={(e) => e.preventDefault()}
                    fallback={<p>{t('WebGL 2 is unavailable')}</p>}
                >
                    {view && (
                        <Network
                            projectModel={projectModel}
                            aerial={aerial}
                            bookmark={bookmark}
                            key={project}
                            editor={editor}
                            view={view}
                            points={points}
                            walk={walk}
                        />
                    )}
                </Canvas>
            )}
        </RendererBoundary>
    )
}
