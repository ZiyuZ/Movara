import { useLayoutEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import {
    CarFront,
    ChartNoAxesCombined,
    Play,
    Route,
    TrafficCone,
    X,
} from 'lucide-react'
import { Button } from '@/components/ui/button'
import { screenPath } from '@/store/viewport'
import { chapters, type Shot } from './tour'
import { jumpToChapter, type TourChapter } from './restart'
import { reduceMotion } from '@/lib/reveal'

export const introMs = 5000
const icons = [Route, TrafficCone, CarFront, ChartNoAxesCombined]

export function Welcome({ start, stop }: { start: () => void; stop: () => void }) {
    const { t } = useTranslation()
    return (
        <div className="demo-intro demo-welcome">
            <section className="demo-card" aria-live="polite">
                <div className="tour-invite">
                    <div className="tour-eyebrow">
                        Movara <span /> {t('Online demo')}
                    </div>
                    <h2>{t('Tour title')}</h2>
                    <p>{t('Tour overview')}</p>
                    <div className="mt-4 flex items-center gap-2">
                        <Button size="sm" onClick={start}>
                            <Play />
                            {t('Start now')}
                        </Button>
                        <Button size="sm" variant="ghost" onClick={stop}>
                            {t('Skip tour')}
                        </Button>
                    </div>
                </div>
                <svg
                    aria-hidden="true"
                    className="tour-plan"
                    viewBox="0 0 154 184"
                    preserveAspectRatio="xMidYMid slice"
                >
                    <path
                        d="M-5 75H54Q67 75 67 62V-6H91V62Q91 75 104 75H161V109H104Q91 109 91 122V190H67V122Q67 109 54 109H-5Z"
                        fill="#23515a"
                        stroke="#73b6b7"
                        strokeWidth="1.2"
                    />
                    <path
                        d="M0 92H64 M94 92H154 M79 0V72 M79 112V184"
                        stroke="#e5c880"
                        strokeWidth="1.2"
                        opacity=".9"
                    />
                    <path
                        d="M0 83H62 M96 83H154 M0 101H62 M96 101H154"
                        stroke="#bfdbdc"
                        strokeDasharray="4 4"
                    />
                    <path
                        d="M58 77V107 M100 77V107 M69 66H89 M69 118H89"
                        stroke="#a8c7cb"
                        strokeWidth="4"
                        strokeDasharray="1 1.6"
                    />
                    <path
                        className="tour-plan-turn"
                        d="M9 97H62Q85 97 85 74V21"
                        fill="none"
                        stroke="#57f1c9"
                        strokeWidth="3"
                    />
                    <circle cx="10" cy="97" r="4" fill="#57f1c9" stroke="#16333d" />
                    <path fill="#57f1c9" d="M85 13L80 24H90Z" />
                    <g fill="#eaf8ff">
                        <rect x="106" y="77" width="11" height="5" rx="1" />
                        <rect x="122" y="77" width="10" height="5" rx="1" />
                        <rect x="71" y="138" width="5" height="11" rx="1" />
                    </g>
                </svg>
                <div className="demo-countdown" style={{ animationDuration: introMs + 'ms' }} />
            </section>
        </div>
    )
}

// Project the same world coordinates used by DrawRoad and the OD solver.
// Both shots hold the camera still. No extra render pass or per-frame React updates.
function Trace({ points, route }: { points: NonNullable<Shot['trace']>; route: boolean }) {
    const [path, setPath] = useState(() => screenPath(points))
    useLayoutEffect(() => {
        const resize = () => setPath(screenPath(points))
        window.addEventListener('resize', resize)
        return () => window.removeEventListener('resize', resize)
    }, [points])
    if (path.length < 2) return null
    const [x, y] = path[0],
        [u, v] = path[path.length - 1]
    const length = Math.round(Math.hypot(points[1].x - points[0].x, points[1].y - points[0].y))
    const d = 'M' + path.join('L')
    return (
        <svg className="tour-trace" aria-hidden="true">
            {route ? (
                <path d={d} pathLength="100" stroke="white" strokeWidth="3" className="tour-flow" />
            ) : (
                <>
                    <path
                        d={d}
                        stroke="currentColor"
                        strokeWidth="16"
                        opacity=".15"
                        pathLength="1"
                        className="tour-stroke"
                    />
                    <path
                        d={d}
                        stroke="currentColor"
                        strokeWidth="2"
                        pathLength="1"
                        className="tour-stroke"
                    />
                    <circle cx={x} cy={y} r="4" />
                    <g className="tour-endpoint">
                        <circle cx={u} cy={v} r="5" />
                        <circle cx={u} cy={v} r="10" stroke="currentColor" />
                        <g
                            transform={`translate(${(x + u) / 2 + (x === u ? 40 : 0)} ${(y + v) / 2 - (y === v ? 25 : 0)})`}
                        >
                            <rect
                                x="-28"
                                y="-10"
                                width="56"
                                height="20"
                                rx="3"
                                fill="var(--primary)"
                            />
                            <text y="4" textAnchor="middle" fill="var(--primary-foreground)">
                                {length} m
                            </text>
                        </g>
                    </g>
                </>
            )}
        </svg>
    )
}

export function TourGuide({ shot, stop }: { shot: Shot; stop: (jump?: boolean) => void }) {
    const { t } = useTranslation()
    const chapter = chapters.findIndex((c) => c.shots.some((s) => s === shot.title))
    const { shots } = chapters[chapter]
    const step = shots.findIndex((s) => s === shot.title)
    const { result, closingSpeed } = shot
    return (
        <>
            {shot.trace && !reduceMotion.matches && (
                <Trace key={shot.title} points={shot.trace} route={chapter === 1} />
            )}
            <div
                className="demo-intro tour-guide"
                data-epilogue={shot.title === 'After the collision' || undefined}
            >
                <div className="tour-bar">
                    <div className="tour-chapters" role="navigation" aria-label={t('Online demo')}>
                        {chapters.map((c, i) => {
                            const Icon = icons[i]
                            const active = i === chapter
                            const done = i < chapter
                            return (
                                <button
                                    key={c.name}
                                    type="button"
                                    className="tour-step"
                                    data-chapter={i}
                                    data-state={active ? 'active' : done ? 'done' : 'upcoming'}
                                    aria-current={active ? 'step' : undefined}
                                    aria-label={t('Jump to chapter', { name: t(c.name) })}
                                    title={t('Jump to chapter', { name: t(c.name) })}
                                    onClick={() => {
                                        if (active) return
                                        stop(true)
                                        jumpToChapter(i as TourChapter)
                                    }}
                                >
                                    <Icon />
                                    <b>0{i + 1}</b>
                                    <span>{t(c.name)}</span>
                                </button>
                            )
                        })}
                        <Button
                            size="icon-xs"
                            variant="ghost"
                            className="ml-auto shrink-0"
                            title={t('End tour')}
                            aria-label={t('End tour')}
                            onClick={() => stop()}
                        >
                            <X />
                        </Button>
                    </div>
                    <div className="tour-status">
                        <div className="tour-caption" aria-live="polite">
                            <span key={shot.title}>{t(shot.title)}</span>
                        </div>
                        <span className="tour-step-count">
                            {step + 1}/{shots.length}
                        </span>
                    </div>
                    <div className="tour-progress" aria-hidden="true">
                        {chapters.map((c, i) => (
                            <span key={c.name}>
                                <i
                                    style={{
                                        transform: `scaleX(${i === chapter ? (step + 1) / shots.length : Number(i < chapter)})`,
                                    }}
                                />
                            </span>
                        ))}
                    </div>
                </div>
                {(result || closingSpeed != null) && (
                    <div className="tour-measures">
                        <b>0.5×</b>
                        {result?.min_ttc_s != null && (
                            <span>
                                {t('Shortest predicted collision time')}{' '}
                                <b>{result.min_ttc_s.toFixed(2)} s</b>
                            </span>
                        )}
                        {result?.min_pet_s != null && (
                            <span>
                                {t('Time between passages')} <b>{result.min_pet_s.toFixed(2)} s</b>
                            </span>
                        )}
                        {closingSpeed != null && (
                            <span>
                                {t('Closing speed at impact')}{' '}
                                <b>{(closingSpeed * 3.6).toFixed(1)} km/h</b>
                            </span>
                        )}
                    </div>
                )}
            </div>
        </>
    )
}
