import type { Vec3 } from '@/generated'
import type { CameraSequence } from '@/lib/cameraSequence'
import { usePreferences } from './preferences'
import { create } from 'zustand'
import { useUI } from './uiStore'

export type Projection = 'auto' | '2d' | '3d'
export type ViewMode = 'perspective' | 'ortho' | 'chase' | 'hood' | 'fly'
type Destination = 'fit' | 'focus' | 'north'
const wipers = ['Auto', 'Slow wipe', 'Fast wipe', 'Wipers off'] as const
export function cycleWipers() {
    useCamera.setState(({ wiper }) => ({
        wiper: wipers[(wipers.indexOf(wiper) + 1) % wipers.length],
    }))
}
interface CameraState {
    wiper: (typeof wipers)[number]
    view: ViewMode
    projection: Projection
    target: Destination | 'look' | null
    point?: Vec3
    distance?: number
    lookAt?: { eye: Vec3; target: Vec3; sequence?: CameraSequence }
    request: number
    street: boolean
}
function defaults(): Pick<CameraState, 'view' | 'projection' | 'street'> {
    switch (useUI.getState().mode) {
        case 'drive':
            return { view: 'chase', projection: 'auto', street: false }
        case 'road':
        case 'traffic':
            return {
                view: usePreferences.getState().ortho ? 'ortho' : 'perspective',
                projection: '2d',
                street: false,
            }
        default:
            return { view: 'perspective', projection: 'auto', street: false }
    }
}
export const useCamera = create<CameraState>(() => ({
    ...defaults(),
    wiper: 'Auto',
    target: null,
    request: 0,
}))
export function currentSequence(camera: CameraState) {
    return camera.target === 'look' ? camera.lookAt?.sequence : undefined
}
export function lookAt(eye: Vec3, target: Vec3, sequence?: CameraSequence) {
    useCamera.setState((s) => ({
        view: 'perspective',
        target: 'look',
        request: s.request + 1,
        lookAt: { eye, target, sequence },
    }))
}
export function changeView(view: ViewMode) {
    if (view === 'fly') {
        if (useUI.getState().mode !== 'drive')
            useCamera.setState({ view, target: null, projection: '3d', street: true })
        return
    }
    useCamera.setState({ view, target: null })
}
export function setProjection(projection: Projection) {
    useCamera.setState((s) => ({
        projection,
        view:
            projection === '2d' &&
            (s.projection === '2d' ? s.view === 'ortho' : usePreferences.getState().ortho)
                ? 'ortho'
                : 'perspective',
        target: null,
    }))
}
export function navigate(target: Destination, point?: Vec3, distance?: number) {
    useCamera.setState((s) => ({
        view: s.view === 'ortho' ? 'ortho' : 'perspective',
        target,
        point,
        distance,
        request: s.request + 1,
    }))
}
const unsubscribe = useUI.subscribe((ui, prev) => {
    if (ui.mode !== prev.mode || ui.sessionId !== prev.sessionId || ui.projectId !== prev.projectId)
        useCamera.setState({ ...defaults(), target: null })
})
if (import.meta.hot) import.meta.hot.dispose(unsubscribe)
export function selectJunction(junctionId: number, clicks = 1) {
    if (useUI.getState().trafficDraft) {
        useUI.setState({ inspector: true })
        return
    }
    if (
        useUI.getState().mode === 'simulate' &&
        ['hood', 'chase'].includes(useCamera.getState().view)
    )
        changeView('perspective')
    useUI.setState({ selected: 'junction', junctionId, entityId: undefined, inspector: true })
    if (clicks === 2) navigate('focus')
}
export function selectEntity(entityId: number, clicks = 1) {
    useUI.setState({ selected: 'entity', entityId, junctionId: undefined, inspector: true })
    if (clicks === 2) navigate('focus')
}

// Camera readouts are mutated in the render loop without notifying React.
export const readouts = {
    mirror: null as HTMLDivElement | null,
    needle: null as SVGSVGElement | null,
    scale: null as HTMLDivElement | null,
}
