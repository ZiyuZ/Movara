import { useRef } from 'react'
import { Group, Panel, Separator, type PanelSize } from 'react-resizable-panels'
import { useUI } from '@/store/uiStore'
import { Palette } from './Actions'
import { Header } from './Header'
import { Drawer, Inspector, Outline, Status } from './Panels'
import { Viewport } from './Viewport'
import { useWorkspace } from './useWorkspace'

export function Workbench() {
    const data = useWorkspace()
    const { outline, inspector, drawer } = useUI()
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
                data-left={outline}
                data-right={inspector}
                data-bottom={drawer}
            >
                <Viewport data={data} />
                <div className="dock bottom-dock" inert={!drawer}>
                    <Group orientation="vertical">
                        <Panel id="space" />
                        <Separator className="split" disabled={!drawer} />
                        <Panel
                            id="drawer"
                            minSize="70px"
                            defaultSize="20%"
                            maxSize="55%"
                            onResize={measure('bottom')}
                        >
                            <Drawer />
                        </Panel>
                    </Group>
                </div>
                <div className="dock">
                    <Group orientation="horizontal">
                        <Panel
                            id="outline"
                            defaultSize="204px"
                            minSize="170px"
                            maxSize="35%"
                            onResize={measure('left')}
                        >
                            <div className="sheet" inert={!outline}>
                                <Outline data={data} />
                            </div>
                        </Panel>
                        <Separator className="split" disabled={!outline} />
                        <Panel id="workspace" minSize="25%" />
                        <Separator className="split" disabled={!inspector} />
                        <Panel
                            id="inspector"
                            defaultSize="244px"
                            minSize="210px"
                            maxSize="35%"
                            onResize={measure('right')}
                        >
                            <div className="sheet" inert={!inspector}>
                                <Inspector data={data} />
                            </div>
                        </Panel>
                    </Group>
                </div>
            </div>
            <Status data={data} />
            <Palette data={data} />
        </main>
    )
}
