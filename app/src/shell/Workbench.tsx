import { RoadInspector, RoadOutline } from '@/road/Panels'
import { useRef, lazy, Suspense } from 'react'
import { Group, Panel, Separator, type PanelSize } from 'react-resizable-panels'
import { useTranslation } from 'react-i18next'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogTitle } from '@/components/ui/dialog'
import { useUI } from '@/store/uiStore'
import { Palette } from './Actions'
import { SceneChoice } from '@/wasm/SceneChoice'
import { PackageDialog } from './PackageDialog'
import { Header } from './Header'
import '@/simulation/lab.css'
import { Inspector, Outline, Status } from './Panels'
import { Shortcuts } from './Shortcuts'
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
    const { t } = useTranslation()
    const data = useWorkspace()
    const docked = !data.empty && !data.welcome
    const { mode, outline, inspector, drawer, panelSizes, layoutVersion, setPanelSize } = useUI()
    const stage = useRef<HTMLDivElement>(null)
    const measure =
        (side: 'left' | 'right' | 'bottom') =>
        ({ inPixels }: PanelSize) => {
            if (inPixels <= 0) return
            stage.current?.style.setProperty('--' + side + '-size', inPixels + 'px')
            const open = side === 'left' ? outline : side === 'right' ? inspector : drawer
            if (open && window.innerWidth > 760) setPanelSize(side, inPixels)
        }
    const leftDefault = `${Math.min(panelSizes.left, Math.max(170, Math.floor(window.innerWidth * 0.34)))}px`
    const rightDefault = `${Math.min(panelSizes.right, Math.max(220, Math.floor(window.innerWidth * 0.34)))}px`
    const bottomDefault = `${Math.min(panelSizes.bottom, Math.max(136, Math.floor(window.innerHeight * 0.5)))}px`
    return (
        <main>
            <Header data={data} />
            <div
                className="stage"
                ref={stage}
                data-left={docked && outline}
                data-right={docked && inspector}
                data-bottom={docked && drawer}
            >
                <Viewport data={data} />
                {docked && (
                    <>
                        <div className="dock bottom-dock" inert={!drawer}>
                            <Group key={`bottom-${layoutVersion}`} orientation="vertical">
                                <Panel id="space" />
                                <Separator className="split" disabled={!drawer} />
                                <Panel
                                    id="drawer"
                                    minSize="136px"
                                    defaultSize={bottomDefault}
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
                            <Group key={`main-${layoutVersion}`} orientation="horizontal">
                                <Panel
                                    id="outline"
                                    defaultSize={leftDefault}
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
                                    defaultSize={rightDefault}
                                    minSize="220px"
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
            {data.chooseScene && <SceneChoice choose={data.chooseScene} cancel={data.cancelScene} />}
            {data.pack && <PackageDialog data={data} pack={data.pack} />}
            <Shortcuts />
            <Dialog open={!!data.leaveDraft} onOpenChange={data.cancelLeave}>
                <DialogContent className="sm:max-w-sm gap-3 p-4">
                    <DialogTitle>{t('Discard draft?')}</DialogTitle>
                    <DialogDescription>{t('Draft warning')}</DialogDescription>
                    <DialogFooter>
                        <Button size="sm" variant="outline" onClick={data.cancelLeave}>
                            {t('Keep editing')}
                        </Button>
                        <Button
                            size="sm"
                            variant="destructive"
                            onClick={() => {
                                data.cancelLeave()
                                data.leaveDraft?.()
                            }}
                        >
                            {t('Discard and continue')}
                        </Button>
                    </DialogFooter>
                </DialogContent>
            </Dialog>
        </main>
    )
}
