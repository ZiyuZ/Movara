import { Group, Panel, Separator } from 'react-resizable-panels'
import { useUI } from '@/store/uiStore'
import { Palette } from './Actions'
import { Header } from './Header'
import { Drawer, Inspector, Outline, Status } from './Panels'
import { Viewport } from './Viewport'
import { useWorkspace } from './useWorkspace'

export function Workbench() {
    const data = useWorkspace()
    const { outline, inspector, drawer } = useUI()
    return (
        <main>
            <Header data={data} />
            <Group orientation="horizontal">
                {outline && (
                    <Panel id="outline" defaultSize="204px" minSize="170px" maxSize="35%">
                        <Outline data={data} />
                    </Panel>
                )}
                {outline && <Separator className="split" />}
                <Panel id="workspace" minSize="240px">
                    <Group orientation="vertical">
                        <Panel id="viewport">
                            <Viewport data={data} />
                        </Panel>
                        {drawer && <Separator className="split" />}
                        {drawer && (
                            <Panel id="drawer" minSize="70px" defaultSize="24%" maxSize="55%">
                                <Drawer />
                            </Panel>
                        )}
                    </Group>
                </Panel>
                {inspector && <Separator className="split" />}
                {inspector && (
                    <Panel id="inspector" defaultSize="244px" minSize="210px" maxSize="35%">
                        <Inspector data={data} />
                    </Panel>
                )}
            </Group>
            <Status data={data} />
            <Palette data={data} />
        </main>
    )
}
