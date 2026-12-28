import { useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Compass, Radar, X } from 'lucide-react'
import type { NetworkView, SignalColor } from '@/generated'
import { Button } from '@/components/ui/button'
import { frameBuffer, hasContact } from '@/store/frameBuffer'
import { usePreferences } from '@/store/preferences'
import { useTheme } from '@/store/theme'
import { useUI } from '@/store/uiStore'
import { motorcycle } from '@/store/actorAssets'
import { angle, observedActor, sampleForRender } from '@/viewport/pose'

const ranges = [80, 140, 240] as const
const WIDTH = 228
const HEIGHT = 148

const signalHex: Record<SignalColor, string> = {
    Green: '#34d399',
    Yellow: '#fbbf24',
    Red: '#f87171',
}

type Ribbon = {
    points: [number, number][]
    minX: number
    maxX: number
    minY: number
    maxY: number
    junction: boolean
    kind: string
}

function buildRibbons(view: NetworkView): Ribbon[] {
    const out: Ribbon[] = []
    for (const s of view.road_surfaces) {
        if (s.kind !== 'driving' && s.kind !== 'biking' && s.kind !== 'sidewalk') continue
        if (s.inner_boundary.length < 2 || s.outer_boundary.length < 2) continue
        let minX = Infinity
        let maxX = -Infinity
        let minY = Infinity
        let maxY = -Infinity
        const points: [number, number][] = []
        // Sample sparsely on long straight surfaces to keep canvas draw calls effortless.
        const step = Math.max(1, Math.floor(s.inner_boundary.length / 24))
        for (let i = 0; i < s.inner_boundary.length; i += step) {
            const p = s.inner_boundary[i]
            points.push([p.x, p.y])
            if (p.x < minX) minX = p.x
            if (p.x > maxX) maxX = p.x
            if (p.y < minY) minY = p.y
            if (p.y > maxY) maxY = p.y
        }
        const lastIn = s.inner_boundary[s.inner_boundary.length - 1]
        points.push([lastIn.x, lastIn.y])
        for (let i = s.outer_boundary.length - 1; i >= 0; i -= step) {
            const p = s.outer_boundary[i]
            points.push([p.x, p.y])
            if (p.x < minX) minX = p.x
            if (p.x > maxX) maxX = p.x
            if (p.y < minY) minY = p.y
            if (p.y > maxY) maxY = p.y
        }
        const firstOut = s.outer_boundary[0]
        points.push([firstOut.x, firstOut.y])
        out.push({ points, minX, maxX, minY, maxY, junction: s.is_junction_lane, kind: s.kind })
    }
    return out
}

export function DrivePip({ view }: { view: NetworkView }) {
    const { t } = useTranslation()
    const canvasRef = useRef<HTMLCanvasElement>(null)
    const [rangeIndex, setRangeIndex] = useState(0)
    const [headingUp, setHeadingUp] = useState(true)
    const rangeM = ranges[rangeIndex]
    const ribbons = useMemo(() => buildRibbons(view), [view])
    const fallbackCenter = useMemo(
        () => ({
            x: (view.bounds_min.x + view.bounds_max.x) / 2,
            y: (view.bounds_min.y + view.bounds_max.y) / 2,
        }),
        [view],
    )

    useEffect(() => {
        const canvas = canvasRef.current
        if (!canvas) return
        const ctx = canvas.getContext('2d')
        if (!ctx) return
        let raf = 0

        function draw() {
            raf = requestAnimationFrame(draw)
            if (!canvas || !ctx) return
            const dpr = Math.min(2, window.devicePixelRatio || 1)
            const w = WIDTH
            const h = HEIGHT
            if (canvas.width !== w * dpr || canvas.height !== h * dpr) {
                canvas.width = w * dpr
                canvas.height = h * dpr
            }
            ctx.setTransform(dpr, 0, 0, dpr, 0, 0)

            const dark = useTheme.getState().theme === 'dark'
            const bg = dark ? '#111820' : '#eef3f7'
            const roadFill = dark ? '#263342' : '#cfdbe5'
            const junctionFill = dark ? '#2f3f51' : '#c2d1de'
            const bikeFill = dark ? '#1d3a42' : '#cde7e4'
            const walkFill = dark ? '#1c2630' : '#dde5ec'
            const ringStroke = dark ? 'rgba(148,163,184,0.16)' : 'rgba(30,41,59,0.12)'
            const textColor = dark ? 'rgba(226,232,240,0.75)' : 'rgba(30,41,59,0.72)'

            ctx.fillStyle = bg
            ctx.fillRect(0, 0, w, h)

            const sample = sampleForRender() ?? frameBuffer.sample()
            const frame = sample?.to ?? frameBuffer.latest()
            const prevFrame = sample?.from ?? frame
            const alpha = sample?.alpha ?? 1
            const selectedId = useUI.getState().entityId
            const target = frame && observedActor(frame, selectedId)

            let ex = fallbackCenter.x
            let ey = fallbackCenter.y
            let eyaw = Math.PI / 2

            if (target) {
                const prevTarget =
                    prevFrame?.snapshot.entities.find((e) => e.id === target.id) ?? target
                ex = prevTarget.pose.position.x + (target.pose.position.x - prevTarget.pose.position.x) * alpha
                ey = prevTarget.pose.position.y + (target.pose.position.y - prevTarget.pose.position.y) * alpha
                eyaw = angle(prevTarget.pose.yaw, target.pose.yaw, alpha)
            }

            const cx = w * 0.5
            const cy = headingUp ? h * 0.62 : h * 0.5
            const scale = (Math.min(w, h) * 0.54) / rangeM
            const cos = Math.cos(eyaw)
            const sin = Math.sin(eyaw)

            const toCanvas = (wx: number, wy: number): [number, number] => {
                const dx = wx - ex
                const dy = wy - ey
                if (headingUp) {
                    const right = dx * sin - dy * cos
                    const fwd = dx * cos + dy * sin
                    return [cx + right * scale, cy - fwd * scale]
                }
                return [cx + dx * scale, cy - dy * scale]
            }

            // Road ribbons (fast AABB culled)
            const cull = rangeM * 1.9
            for (const kind of ['sidewalk', 'biking', 'driving'] as const) {
                for (const r of ribbons) {
                    if (r.kind !== kind) continue
                    if (
                        r.maxX < ex - cull ||
                        r.minX > ex + cull ||
                        r.maxY < ey - cull ||
                        r.minY > ey + cull
                    )
                        continue
                    ctx.beginPath()
                    for (let i = 0; i < r.points.length; i++) {
                        const [sx, sy] = toCanvas(r.points[i][0], r.points[i][1])
                        if (i === 0) ctx.moveTo(sx, sy)
                        else ctx.lineTo(sx, sy)
                    }
                    ctx.closePath()
                    ctx.fillStyle =
                        kind === 'sidewalk'
                            ? walkFill
                            : kind === 'biking'
                              ? bikeFill
                              : r.junction
                                ? junctionFill
                                : roadFill
                    ctx.fill()
                }
            }

            // Tactical range ring
            ctx.save()
            ctx.strokeStyle = ringStroke
            ctx.lineWidth = 1
            ctx.setLineDash([3, 3])
            ctx.beginPath()
            ctx.arc(cx, cy, (rangeM * 0.5) * scale, 0, Math.PI * 2)
            ctx.stroke()
            ctx.restore()

            if (frame) {
                // Live junction signals
                for (const sig of frame.snapshot.junction_signals) {
                    if (Math.abs(sig.x - ex) > cull || Math.abs(sig.y - ey) > cull) continue
                    const [sx, sy] = toCanvas(sig.x, sig.y)
                    if (sx < -10 || sx > w + 10 || sy < -10 || sy > h + 10) continue
                    ctx.fillStyle = dark ? 'rgba(15,23,32,0.88)' : 'rgba(255,255,255,0.92)'
                    ctx.beginPath()
                    ctx.arc(sx, sy, 6.5, 0, Math.PI * 2)
                    ctx.fill()
                    const pips: readonly [number, number, SignalColor][] = [
                        [0, -3.2, sig.north_approach],
                        [0, 3.2, sig.south_approach],
                        [3.2, 0, sig.east_approach],
                        [-3.2, 0, sig.west_approach],
                    ]
                    for (const [ox, oy, color] of pips) {
                        let px = ox
                        let py = oy
                        if (headingUp) {
                            // World offset (+ox East, -oy North) rotated into heading-up frame
                            const wy = -oy
                            px = ox * sin - wy * cos
                            py = -(ox * cos + wy * sin)
                        }
                        ctx.fillStyle = signalHex[color]
                        ctx.beginPath()
                        ctx.arc(sx + px, sy + py, 1.7, 0, Math.PI * 2)
                        ctx.fill()
                    }
                }

                // Hazards
                for (const hz of frame.snapshot.hazards) {
                    const [sx, sy] = toCanvas(hz.pose.position.x, hz.pose.position.y)
                    if (sx < -8 || sx > w + 8 || sy < -8 || sy > h + 8) continue
                    ctx.fillStyle = '#f97316'
                    ctx.beginPath()
                    ctx.moveTo(sx, sy - 4)
                    ctx.lineTo(sx + 3.8, sy + 3)
                    ctx.lineTo(sx - 3.8, sy + 3)
                    ctx.closePath()
                    ctx.fill()
                }

                // Dynamic participants
                const prevEntities = prevFrame?.snapshot.entities ?? frame.snapshot.entities
                let j = 0
                for (const e of frame.snapshot.entities) {
                    while (j < prevEntities.length && prevEntities[j].id < e.id) j++
                    const p = prevEntities[j]?.id === e.id ? prevEntities[j] : e
                    const wx = p.pose.position.x + (e.pose.position.x - p.pose.position.x) * alpha
                    const wy = p.pose.position.y + (e.pose.position.y - p.pose.position.y) * alpha
                    if (Math.abs(wx - ex) > cull || Math.abs(wy - ey) > cull) continue
                    const [sx, sy] = toCanvas(wx, wy)
                    if (sx < -10 || sx > w + 10 || sy < -10 || sy > h + 10) continue

                    const isTarget = target?.id === e.id
                    const contact = hasContact(frame.snapshot.active_contacts, e.id)
                    if (contact) {
                        ctx.strokeStyle = '#ef4444'
                        ctx.lineWidth = 1.6
                        ctx.beginPath()
                        ctx.arc(sx, sy, 8, 0, Math.PI * 2)
                        ctx.stroke()
                    }
                    if (isTarget) continue

                    const yaw = angle(p.pose.yaw, e.pose.yaw, alpha)
                    // Canvas rotation for entity forward vector
                    const screenAngle = headingUp ? eyaw - yaw - Math.PI / 2 : -yaw

                    if (e.kind === 'Pedestrian') {
                        ctx.fillStyle = '#fbbf24'
                        ctx.strokeStyle = dark ? '#0f172a' : '#ffffff'
                        ctx.lineWidth = 1
                        ctx.beginPath()
                        ctx.arc(sx, sy, 2.3, 0, Math.PI * 2)
                        ctx.fill()
                        ctx.stroke()
                    } else if (e.kind === 'Cyclist' || motorcycle(e.vehicle_body)) {
                        ctx.save()
                        ctx.translate(sx, sy)
                        ctx.rotate(screenAngle)
                        ctx.fillStyle = e.kind === 'Cyclist' ? '#c084fc' : '#fb923c'
                        ctx.fillRect(-3, -1.5, 6, 3)
                        ctx.restore()
                    } else {
                        const rect = 'Rectangle' in e.footprint ? e.footprint.Rectangle : undefined
                        const len = Math.max(5.5, (rect?.length ?? 4.5) * scale)
                        const wid = Math.max(3, (rect?.width ?? 1.9) * scale)
                        ctx.save()
                        ctx.translate(sx, sy)
                        ctx.rotate(screenAngle)
                        ctx.fillStyle = e.kind === 'EgoVehicle' ? '#14b8a6' : dark ? '#60a5fa' : '#2563eb'
                        ctx.strokeStyle = dark ? '#0f172a' : '#ffffff'
                        ctx.lineWidth = 0.8
                        ctx.fillRect(-len / 2, -wid / 2, len, wid)
                        ctx.strokeRect(-len / 2, -wid / 2, len, wid)
                        ctx.restore()
                    }
                }

                // Observed / Ego chevron + forward FOV sector
                if (target) {
                    const [sx, sy] = toCanvas(ex, ey)
                    const screenAngle = headingUp ? -Math.PI / 2 : -eyaw
                    ctx.save()
                    ctx.translate(sx, sy)
                    ctx.rotate(screenAngle)
                    // Subtle forward view cone
                    ctx.fillStyle = dark ? 'rgba(20,184,166,0.16)' : 'rgba(13,148,136,0.14)'
                    ctx.beginPath()
                    ctx.moveTo(0, 0)
                    ctx.arc(0, 0, 26, -0.46, 0.46)
                    ctx.closePath()
                    ctx.fill()
                    // Crisp navigation chevron
                    ctx.fillStyle = '#00d9b8'
                    ctx.strokeStyle = dark ? '#082f2c' : '#ffffff'
                    ctx.lineWidth = 1.2
                    ctx.beginPath()
                    ctx.moveTo(6.5, 0)
                    ctx.lineTo(-4.5, -4.2)
                    ctx.lineTo(-2.2, 0)
                    ctx.lineTo(-4.5, 4.2)
                    ctx.closePath()
                    ctx.fill()
                    ctx.stroke()
                    ctx.restore()
                }
            }

            // North compass badge (bottom-left inside canvas)
            const nx = 16
            const ny = h - 16
            const northAngle = headingUp ? Math.atan2(-sin, -cos) : -Math.PI / 2
            ctx.save()
            ctx.translate(nx, ny)
            ctx.fillStyle = dark ? 'rgba(15,23,32,0.72)' : 'rgba(255,255,255,0.82)'
            ctx.beginPath()
            ctx.arc(0, 0, 10, 0, Math.PI * 2)
            ctx.fill()
            ctx.rotate(northAngle + Math.PI / 2)
            ctx.fillStyle = '#ef4444'
            ctx.beginPath()
            ctx.moveTo(0, -7.5)
            ctx.lineTo(2.8, 1)
            ctx.lineTo(0, -0.8)
            ctx.lineTo(-2.8, 1)
            ctx.closePath()
            ctx.fill()
            ctx.restore()

            // Scale label (bottom-right)
            ctx.fillStyle = textColor
            ctx.font = '500 10px ui-monospace, SFMono-Regular, Menlo, monospace'
            ctx.textAlign = 'right'
            ctx.fillText(`${rangeM} m`, w - 7, h - 7)
        }

        raf = requestAnimationFrame(draw)
        return () => cancelAnimationFrame(raf)
    }, [ribbons, fallbackCenter, rangeM, headingUp])

    return (
        <div role="region" className="drive-pip" aria-label={t('Tactical map')}>
            <div className="drive-pip-head">
                <span className="flex items-center gap-1 truncate font-medium">
                    <Radar className="size-3.5 text-primary" />
                    {t('Tactical map')}
                </span>
                <div className="flex items-center gap-0.5">
                    <Button
                        size="xs"
                        variant="ghost"
                        className="h-5 px-1 font-mono text-[10.5px]"
                        title={t('Cycle map range')}
                        onMouseDown={(e) => e.preventDefault()}
                        onClick={(e) => {
                            e.currentTarget.blur()
                            setRangeIndex((i) => (i + 1) % ranges.length)
                        }}
                    >
                        {rangeM}m
                    </Button>
                    <Button
                        size="xs"
                        variant="ghost"
                        className="h-5 px-1 font-mono text-[10.5px]"
                        title={t(headingUp ? 'Heading up' : 'North up')}
                        aria-label={t(headingUp ? 'Heading up' : 'North up')}
                        onMouseDown={(e) => e.preventDefault()}
                        onClick={(e) => {
                            e.currentTarget.blur()
                            setHeadingUp((v) => !v)
                        }}
                    >
                        <Compass className="size-3" />
                        {headingUp ? 'HDG' : 'N'}
                    </Button>
                    <Button
                        size="icon-xs"
                        variant="ghost"
                        className="size-5"
                        aria-label={t('Close tactical map')}
                        title={t('Close tactical map')}
                        onMouseDown={(e) => e.preventDefault()}
                        onClick={(e) => {
                            e.currentTarget.blur()
                            usePreferences.setState({ drivePip: false })
                        }}
                    >
                        <X className="size-3" />
                    </Button>
                </div>
            </div>
            <canvas
                ref={canvasRef}
                width={WIDTH}
                height={HEIGHT}
                style={{ width: WIDTH, height: HEIGHT }}
                className="block cursor-pointer"
                title={t('Click to cycle map range')}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => setRangeIndex((i) => (i + 1) % ranges.length)}
            />
        </div>
    )
}
