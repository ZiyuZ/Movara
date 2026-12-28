import { useEffect } from 'react'
import { useTranslation } from 'react-i18next'
import { Keyboard } from 'lucide-react'
import { Dialog, DialogContent, DialogTitle } from '@/components/ui/dialog'
import { useUI, type Workspace } from '@/store/uiStore'

type ShortcutItem = readonly [string, string]
type ShortcutGroup = {
    id: 'global' | Workspace
    title: string
    items: readonly ShortcutItem[]
}

const groups: readonly ShortcutGroup[] = [
    {
        id: 'global',
        title: 'Global & viewport',
        items: [
            ['Command palette', 'Ctrl K'],
            ['Settings', 'Ctrl ,'],
            ['Export project', 'Ctrl S'],
            ['Keyboard shortcuts', '?'],
            ['Viewport context menu', 'Right-click'],
            ['Orbit camera', 'Right-drag'],
            ['Focus selection', 'Double-click'],
            ['Scrub numeric field', 'Alt + Drag'],
        ],
    },
    {
        id: 'road',
        title: 'Road editing',
        items: [
            ['Select', 'V'],
            ['Draw road', 'R'],
            ['Axis / angle lock', 'Shift'],
            ['Delete road', 'Del / Backspace'],
            ['Undo / Redo', 'Ctrl Z / Ctrl Shift Z'],
            ['Cancel tool', 'Esc / Right-click'],
        ],
    },
    {
        id: 'traffic',
        title: 'Traffic planning',
        items: [
            ['Undo / Redo', 'Ctrl Z / Ctrl Shift Z'],
            ['Cancel draft or deselect', 'Esc'],
            ['Focus junction', 'Double-click'],
        ],
    },
    {
        id: 'drive',
        title: 'Driving controls',
        items: [
            ['Throttle / Brake', 'W / S · ↑ / ↓'],
            ['Steering', 'A / D · ← / →'],
            ['Emergency brake', 'Space'],
            ['Reverse', 'R'],
            ['Turn indicators', 'Q / E'],
            ['Hazard lights', 'H'],
            ['Wipers', 'B'],
            ['Run forward', 'Shift + W'],
        ],
    },
]

const keyLabels: Record<string, true> = {
    Space: true,
    'Right-click': true,
    'Right-drag': true,
    'Double-click': true,
    'Alt + Drag': true,
    'Esc / Right-click': true,
}

export function Shortcuts() {
    const { t } = useTranslation()
    const open = useUI((s) => s.shortcuts)
    const mode = useUI((s) => s.mode)
    useEffect(() => {
        function onKey(e: KeyboardEvent) {
            if (e.defaultPrevented || e.isComposing || e.repeat || e.ctrlKey || e.metaKey || e.altKey)
                return
            if (e.key !== '?') return
            const target = e.target instanceof Element ? e.target : document.activeElement
            if (
                target?.closest(
                    'input,textarea,select,[contenteditable],[role="combobox"][aria-expanded="true"]',
                )
            )
                return
            const current = useUI.getState().shortcuts
            if (!current && document.querySelector('[role="dialog"],[role="alertdialog"]')) return
            e.preventDefault()
            useUI.setState({ shortcuts: !current })
        }
        window.addEventListener('keydown', onKey)
        return () => window.removeEventListener('keydown', onKey)
    }, [])
    return (
        <Dialog open={open} onOpenChange={(shortcuts) => useUI.setState({ shortcuts })}>
            <DialogContent
                aria-describedby={undefined}
                className="shortcuts-dialog gap-0 overflow-hidden rounded-md p-0 sm:max-w-[660px]"
            >
                <DialogTitle className="flex items-center gap-2 border-b px-4 py-3 text-sm">
                    <Keyboard className="size-4 text-primary" />
                    {t('Keyboard shortcuts')}
                    <kbd className="ml-auto mr-7 font-mono text-[11px] font-normal">?</kbd>
                </DialogTitle>
                <div className="shortcuts-grid max-h-[74vh] overflow-auto p-4">
                    {groups.map((group) => (
                        <section
                            key={group.id}
                            className="shortcuts-group"
                            data-active={
                                group.id === mode ||
                                (group.id === 'global' && mode === 'simulate') ||
                                undefined
                            }
                        >
                            <h4>{t(group.title)}</h4>
                            <dl className="driving-keys grid gap-1.5">
                                {group.items.map(([label, keys]) => (
                                    <div key={label} className="flex items-center justify-between gap-3">
                                        <dt className="text-muted-foreground">{t(label)}</dt>
                                        <dd className="font-mono">
                                            {keyLabels[keys] ? t(keys) : keys}
                                        </dd>
                                    </div>
                                ))}
                            </dl>
                        </section>
                    ))}
                </div>
            </DialogContent>
        </Dialog>
    )
}
