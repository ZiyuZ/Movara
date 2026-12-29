import { useEffect, useReducer } from 'react'
import { useTranslation } from 'react-i18next'
import { Pause, Play, RotateCcw, SkipBack, SkipForward, X } from 'lucide-react'
import { Button } from '@/components/ui/button'
import type { CameraSequence } from '@/lib/cameraSequence'
import { lookAt } from '@/store/camera'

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
            if (event.key === 'Escape' && !event.defaultPrevented) close(sequence)
        }
        window.addEventListener('keydown', cancel)
        return () => window.removeEventListener('keydown', cancel)
    }, [sequence])
    const { time, duration, index, playing } = sequence
    const end = time === duration
    const action = end ? t('Replay sequence') : playing ? t('Pause sequence') : t('Play sequence')
    function seek(t: number) {
        sequence.seek(t)
        redraw()
    }
    return (
        <div className="camera-player" role="group" aria-label={sequence.name}>
            <Button variant="ghost" size="icon-xs" aria-label={t('Previous shot')}
                onClick={() => seek(sequence.starts[Math.max(0, index - 1)])}>
                <SkipBack />
            </Button>
            <Button variant="ghost" size="icon-xs" aria-label={action}
                onClick={() => { sequence.toggle(); redraw() }}>
                {end ? <RotateCcw /> : playing ? <Pause /> : <Play />}
            </Button>
            <Button variant="ghost" size="icon-xs" aria-label={t('Next shot')}
                disabled={index + 1 >= sequence.shots.length}
                onClick={() => seek(sequence.starts[index + 1])}>
                <SkipForward />
            </Button>
            <div className="min-w-0 flex-1 mx-1">
                <div className="flex gap-3 items-center">
                    <strong className="truncate mr-auto">{sequence.shot.label}</strong>
                    <span className="text-muted-foreground tabular-nums">{clock(time)} / {clock(duration)}</span>
                </div>
                <input type="range" aria-label={t('Sequence time')} min={0} max={duration} step="any"
                    value={time} onChange={(event) => seek(event.currentTarget.valueAsNumber)} />
            </div>
            <Button variant="ghost" size="icon-xs" aria-label={t('End sequence')}
                onClick={() => close(sequence)}><X /></Button>
        </div>
    )
}
