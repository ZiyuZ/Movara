import { useEffect, useReducer } from 'react'
import { useTranslation } from 'react-i18next'
import { ChevronDown, Pause, Play, RotateCcw, SkipBack, SkipForward, X } from 'lucide-react'
import { Button } from '@/components/ui/button'
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuLabel,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { NumberInput } from '@/components/ui/number-input'
import type { CameraSequence } from '@/lib/cameraSequence'
import { lookAt } from '@/store/camera'
import { Hint } from './Actions'

const clock = (s: number) =>
    Math.floor(s / 60) + ':' + String(Math.floor(s % 60)).padStart(2, '0')

function close(sequence: CameraSequence) {
    // Leave the user at the last displayed pose, ready for orbit or free flight.
    lookAt({ ...sequence.eye }, { ...sequence.target })
}

export function CameraPlayer({ sequence }: { sequence: CameraSequence }) {
    const { t } = useTranslation()
    const [, redraw] = useReducer((n) => n + 1, 0)
    useEffect(() => {
        if (!sequence.playing) return
        const timer = window.setInterval(redraw, 100)
        return () => window.clearInterval(timer)
    }, [sequence, sequence.playing])
    useEffect(() => {
        function cancel(event: KeyboardEvent) {
            if (event.key !== 'Escape' || event.defaultPrevented || event.isComposing) return
            if (!document.querySelector('[role="dialog"], [role="menu"]')) close(sequence)
        }
        window.addEventListener('keydown', cancel)
        return () => window.removeEventListener('keydown', cancel)
    }, [sequence])
    const { time, duration, index, playing } = sequence
    const end = time === duration
    const action = end ? t('Replay sequence') : playing ? t('Pause sequence') : t('Play sequence')
    function pauseForEdit() {
        if (sequence.playing) {
            sequence.toggle()
            redraw()
        }
    }
    function seek(seconds: number) {
        sequence.seek(seconds)
        redraw()
    }
    return (
        <div className="camera-player" role="group" aria-label={sequence.name}>
            <Hint label={t('Previous shot')}>
                <Button variant="ghost" size="icon-xs" aria-label={t('Previous shot')}
                    onClick={() => seek(sequence.starts[Math.max(0, index - 1)])}>
                    <SkipBack />
                </Button>
            </Hint>
            <Hint label={action}>
                <Button variant="ghost" size="icon-xs" aria-label={action}
                    onClick={() => { sequence.toggle(); redraw() }}>
                    {end ? <RotateCcw /> : playing ? <Pause /> : <Play />}
                </Button>
            </Hint>
            <Hint label={t('Next shot')}>
                <Button variant="ghost" size="icon-xs" aria-label={t('Next shot')}
                    disabled={index + 1 >= sequence.shots.length}
                    onClick={() => seek(sequence.starts[index + 1])}>
                    <SkipForward />
                </Button>
            </Hint>
            <DropdownMenu>
                <DropdownMenuTrigger asChild>
                    <Button className="shot-menu" size="xs" variant="ghost"
                        aria-label={t('Select shot')} title={sequence.shot.label}>
                        <span className="truncate">{sequence.shot.label}</span>
                        <ChevronDown />
                    </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent side="top" align="start">
                    <DropdownMenuLabel className="text-xs text-muted-foreground">
                        {sequence.name}
                    </DropdownMenuLabel>
                    {sequence.shots.map((shot, i) => (
                        <DropdownMenuItem key={i} aria-current={i === index || undefined}
                            onSelect={() => seek(sequence.starts[i])}>
                            <span className="font-mono text-xs text-muted-foreground">
                                {clock(sequence.starts[i])}
                            </span>
                            <span className={i === index ? 'font-semibold' : undefined}>
                                {shot.label}
                            </span>
                        </DropdownMenuItem>
                    ))}
                </DropdownMenuContent>
            </DropdownMenu>
            <div className="shot-time" onPointerDownCapture={pauseForEdit} onFocus={pauseForEdit}>
                <NumberInput label={t('Sequence time')} step={duration < 1 ? 0.001 : 0.1}
                    value={Math.min(duration, Number(time.toFixed(duration < 1 ? 3 : 1)))}
                    max={duration} set={seek} />
                <span> / {Number(duration.toFixed(3))} s</span>
            </div>
            <Hint label={t('End sequence') + ' · Esc'}>
                <Button variant="ghost" size="icon-xs" aria-label={t('End sequence')}
                    onClick={() => close(sequence)}>
                    <X />
                </Button>
            </Hint>
        </div>
    )
}
