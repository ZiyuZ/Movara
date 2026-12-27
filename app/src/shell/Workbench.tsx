import { RoadInspector, RoadOutline } from '@/road/Panels'
import { useRef, lazy, Suspense } from 'react'
import { Group, Panel, Separator, type PanelSize } from 'react-resizable-panels'
import { useUI } from '@/store/uiStore'
import { Palette } from './Actions'
import { Header } from './Header'
import '@/simulation/lab.css'
import { Inspector, Outline, Status } from './Panels'
import { Viewport } from './Viewport'
import { useWorkspace } from './useWorkspace'

const Drawer = lazy(() => import('@/simulation/Drawer').then((m) => ({ default: m.Drawer })))
const TrafficOutline = lazy(() =>
    import('@/traffic/Workspace').then((m) => ({ default: m.TrafficOutline })),
)
const TrafficInspector = lazy(() =>
    import('@/traffic/Workspace').then((m) => ({ default: m.TrafficInspector })),
)

export function Workbench() {
    const data = useWorkspace()
    const { mode, outline, inspector, drawer } = useUI()
    const stage = useRef<HTMLDivElement>(null)
    const measure =
        (side: string) =>
        ({ inPixels }: PanelSize) =>
            stage.current?.style.setProperty('--' + side + '-size', inPixels + 'px')
    return (
        <main>
            <Header data={data} />
            <div
                className="stage"
                ref={stage}
                data-left={!data.empty && outline}
                data-right={!data.empty && inspector}
                data-bottom={!data.empty && drawer}
            >
                <Viewport data={data} />
                {!data.empty && (
                    <>
                        <div className="dock bottom-dock" inert={!drawer}>
                            <Group orientation="vertical">
                                <Panel id="space" />
                                <Separator className="split" disabled={!drawer} />
                                <Panel
                                    id="drawer"
                                    minSize="136px"
                                    defaultSize="155px"
                                    maxSize="55%"
                                    onResize={measure('bottom')}
                                >
                                    {drawer && (
                                        <Suspense fallback={null}>
                                            <Drawer />
                                        </Suspense>
                                    )}
                                </Panel>
                            </Group>
                        </div>
                        <div className="dock">
                            <Group orientation="horizontal">
                                <Panel
                                    id="outline"
                                    defaultSize="218px"
                                    minSize="170px"
                                    maxSize="35%"
                                    onResize={measure('left')}
                                >
                                    <div className="sheet" inert={!outline}>
                                        {mode === 'road' && data.active ? (
                                            <RoadOutline data={data} />
                                        ) : mode === 'traffic' && data.active ? (
                                            <Suspense fallback={null}>
                                                <TrafficOutline data={data} />
                                            </Suspense>
                                        ) : (
                                            <Outline data={data} />
                                        )}
                                    </div>
                                </Panel>
                                <Separator className="split" disabled={!outline} />
                                <Panel id="workspace" minSize="25%" />
                                <Separator className="split" disabled={!inspector} />
                                <Panel
                                    id="inspector"
                                    defaultSize="268px"
                                    minSize="210px"
                                    maxSize="35%"
                                    onResize={measure('right')}
                                >
                                    <div className="sheet" inert={!inspector}>
                                        {mode === 'road' && data.active ? (
                                            <RoadInspector data={data} />
                                        ) : mode === 'traffic' && data.active ? (
                                            <Suspense fallback={null}>
                                                <TrafficInspector data={data} />
                                            </Suspense>
                                        ) : (
                                            <Inspector data={data} />
                                        )}
                                    </div>
                                </Panel>
                            </Group>
                        </div>
                    </>
                )}
            </div>
            <Status data={data} />
            <Palette data={data} />
        </main>
    )
}
