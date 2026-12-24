import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { X } from 'lucide-react'
import { Button } from '@/components/ui/button'
import type { ProfileGuide } from '@/generated'
import type { RoadEditor } from './useRoad'

export function fixedKnot(g: ProfileGuide, i: number) {
    const s = g.points[i][0]
    return (
        (i === 0 && g.fixed[0]) ||
        (i === g.points.length - 1 && g.fixed[1]) ||
        g.levels.some(([a, b]) => a - 1e-5 <= s && s <= b + 1e-5)
    )
}

export function ProfileChart({ editor, large = false }: { editor: RoadEditor; large?: boolean }) {
    const { t } = useTranslation()
    const [drag, set] = useState<{ index: number; start: number; scale: number; height: number }>()
    const road = editor.road
    const guide = road?.profile
    if (!road || !guide) return null
    const points = guide.points
    const heights = points.flatMap(([s, z, g], i) => [
        z,
        z + (g * ((points[i + 1]?.[0] ?? s) - s)) / 300,
        z - (g * (s - (points[i - 1]?.[0] ?? s))) / 300,
    ])
    const min = Math.min(...heights),
        max = Math.max(...heights)
    const span = Math.max(max - min, 1)
    const width = large ? 720 : 200,
        height = large ? 134 : 72,
        pad = large ? 26 : 10
    const x = (s: number) => 8 + ((width - 16) * s) / road.length
    const y = (z: number) => height / 2 - ((height - 2 * pad) * (z - (min + max) / 2)) / span
    const preview = points.slice()
    if (drag) {
        const [s, , g] = points[drag.index]
        preview[drag.index] = [s, drag.height, g]
    }
    const stations = new Set<number>()
    let last = -Infinity
    for (const [s] of points) {
        if (s === road.length || (x(s) - last > 44 && x(road.length) - x(s) > 44)) {
            stations.add(s)
            last = x(s)
        }
    }
    const chart = (
        <svg
            viewBox={`0 0 ${width} ${height}`}
            className="w-full bg-muted/60 touch-none"
            preserveAspectRatio="none"
            style={{ height: large ? height : 82 }}
            aria-label={t('Elevation profile')}
            onPointerCancel={() => set(undefined)}
            onLostPointerCapture={() => set(undefined)}
            onKeyDown={(e) => {
                if (e.key === 'Escape' && drag) {
                    e.stopPropagation()
                    set(undefined)
                }
            }}
            tabIndex={0}
            onPointerMove={(e) => {
                if (!drag) return
                const z = points[drag.index][1] + (drag.start - e.clientY) * drag.scale
                set({ ...drag, height: Math.round(z * 100) / 100 })
            }}
            onPointerUp={() => {
                if (drag && drag.height !== points[drag.index][1])
                    editor.submit([{ kind: 'road_profile', id: road.id, points: preview }])
                set(undefined)
            }}
        >
            {guide.levels.map(([a, b]) => (
                <rect
                    key={a}
                    x={x(a)}
                    width={x(b) - x(a)}
                    height={height}
                    fill="currentColor"
                    opacity=".07"
                />
            ))}
            {large &&
                [0.25, 0.5, 0.75].map((k) => (
                    <path
                        key={k}
                        d={`M0 ${height * k}H${width}`}
                        stroke="var(--border)"
                        strokeDasharray="5 3"
                    />
                ))}
            <path
                d={preview
                    .map(([s, z, g], i) => {
                        if (!i) return 'M' + x(s) + ' ' + y(z)
                        const [start, h, prev] = preview[i - 1],
                            dx = (s - start) / 3
                        return (
                            'C' +
                            [
                                x(start + dx),
                                y(h + (prev * dx) / 100),
                                x(s - dx),
                                y(z - (g * dx) / 100),
                                x(s),
                                y(z),
                            ].join(' ')
                        )
                    })
                    .join(' ')}
                fill="none"
                stroke="var(--primary)"
                strokeWidth={1.6}
            />
            {preview.map(([s, z], i) => {
                const locked = fixedKnot(guide, i) || editor.pending
                return (
                    <g key={s}>
                        <circle
                            cx={x(s)}
                            cy={y(z)}
                            r={large ? 4 : 3}
                            fill={locked ? 'var(--muted-foreground)' : 'var(--primary)'}
                            stroke="var(--background)"
                            strokeWidth="1"
                        />
                        <circle
                            cx={x(s)}
                            cy={y(z)}
                            r={8}
                            fill="transparent"
                            style={{ cursor: locked ? 'default' : 'ns-resize' }}
                            onPointerDown={(e) => {
                                if (locked || e.button !== 0) return
                                const svg = e.currentTarget.ownerSVGElement!
                                svg.focus({ preventScroll: true })
                                svg.setPointerCapture(e.pointerId)
                                set({
                                    index: i,
                                    start: e.clientY,
                                    height: z,
                                    scale:
                                        (span * height) /
                                        ((height - 2 * pad) * svg.getBoundingClientRect().height),
                                })
                            }}
                        >
                            <title>
                                {s.toFixed(1)} m · {z.toFixed(2)} m
                            </title>
                        </circle>
                        {large && stations.has(s) && (
                            <text
                                x={x(s)}
                                y={height - 5}
                                fill="currentColor"
                                fontSize="10"
                                textAnchor={
                                    i === 0 ? 'start' : i === points.length - 1 ? 'end' : 'middle'
                                }
                            >
                                {s.toFixed(1)}
                            </text>
                        )}
                    </g>
                )
            })}
        </svg>
    )
    if (!large) return chart
    return (
        <div className="profile-chart">
            <div className="flex gap-2 items-center">
                <strong>
                    {t('Elevation profile')} · R{road.id}
                </strong>
                <span className="font-mono">
                    {drag
                        ? drag.height.toFixed(2) + ' m'
                        : min.toFixed(2) + ' – ' + max.toFixed(2) + ' m'}
                </span>
                <span className="truncate text-muted-foreground">{t('Profile drag')}</span>
                <Button
                    variant="ghost"
                    size="icon-xs"
                    aria-label={t('Close')}
                    className="ml-auto"
                    onClick={() => editor.showProfile(false)}
                >
                    <X />
                </Button>
            </div>
            {chart}
        </div>
    )
}
