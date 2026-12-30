import { useQuery } from '@tanstack/react-query'
import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { ArrowRight } from 'lucide-react'
import { apiBase, manifestUrl } from '@/api/http'
import type { AssetManifest, NetworkView, Vec3 } from '@/generated'
import { projectKey, validOrthophoto, type ProjectMap } from '@/lib/orthophoto'
import { reduceMotion } from '@/lib/reveal'
import { useCamera } from '@/store/camera'
import { preparingView, usePreparation } from '@/store/loading'
import { useUI } from '@/store/uiStore'
import { usePreferences } from '@/store/preferences'
import { demo, packages, packageFile } from '@/wasm/transport'
import { acquireAerial } from '@/viewport/aerialTextures'

export function useProjectMap(name?: string) {
    const projectId = useUI((s) => s.projectId)
    return (
        useQuery({
            queryKey: ['orthophoto', projectId, name],
            enabled: !!name && (!demo || !!(projectId && packages.get(projectId)?.aerial)),
            retry: false,
            staleTime: 60_000,
            queryFn: async ({ signal }) => {
                if (demo) {
                    const path = projectId && packages.get(projectId)?.aerial
                    if (!path) return null
                    const m: unknown = await (await packageFile(path, signal)).json()
                    return validOrthophoto(m)
                        ? { ...m, url: path.slice(0, -'.ortho.json'.length) + '/' }
                        : null
                }
                const reply = await fetch(manifestUrl(projectId), { signal })
                if (!reply.ok) return null
                const { orthophotos }: AssetManifest = await reply.json()
                const entry = Object.entries(orthophotos ?? {}).find(
                    ([n]) => projectKey(n) === projectKey(name!),
                )
                if (!entry) return null
                if (!entry[1].endsWith('.ortho.json')) return null
                const path = entry[1].split('/').map(encodeURIComponent).join('/')
                const url = new URL('assets/' + path, apiBase).href
                const data = await fetch(url, { signal })
                if (!data.ok) return null
                const m: unknown = await data.json()
                return validOrthophoto(m)
                    ? { ...m, url: url.slice(0, -'.ortho.json'.length) + '/' }
                    : null
            },
        }).data ?? undefined
    )
}

export function AerialCredit({ map }: { map: ProjectMap }) {
    const { t } = useTranslation()
    return (
        <div className="aerial-credit">
            <span>
                {map.source} · {map.acquired} · {map.sourceResolution} m
                {map.syntheticDetail && ' + ' + t('Scene details')}
            </span>
            <span>{map.credit}</span>
        </div>
    )
}

// One path per road surface, taken from the active network including edits.
// Rasterize once at display resolution, then uncover with the compositor.
function drawRoads(canvas: HTMLCanvasElement, view: NetworkView, map: ProjectMap) {
    const [left, bottom, right, top] = map.bounds
    const scale = Math.min(0.5, 4096 / Math.max(right - left, top - bottom))
    canvas.width = Math.round((right - left) * scale)
    canvas.height = Math.round((top - bottom) * scale)
    const ctx = canvas.getContext('2d')!
    ctx.scale(scale, scale)
    ctx.translate(-left, top)
    ctx.fillStyle = '#efedbd'
    ctx.strokeStyle = '#efedbd'
    ctx.lineJoin = 'round'
    ctx.lineWidth = 1.6
    for (const r of view.road_surfaces) {
        if (r.kind !== 'driving') continue
        const a = r.inner_boundary,
            b = r.outer_boundary
        if (!a.length || !b.length) continue
        ctx.beginPath()
        ctx.moveTo(a[0].x, -a[0].y)
        for (let i = 1; i < a.length; i++) ctx.lineTo(a[i].x, -a[i].y)
        for (let i = b.length - 1; i >= 0; i--) ctx.lineTo(b[i].x, -b[i].y)
        ctx.closePath()
        ctx.fill()
        ctx.stroke()
    }
}

function Reveal({
    map,
    view,
    target,
    title,
    done,
}: {
    map: ProjectMap
    view: NetworkView
    target: Vec3
    title: string
    done: () => void
}) {
    const { t } = useTranslation()
    const drawing = useRef<HTMLCanvasElement>(null)
    const photo = useRef<HTMLCanvasElement>(null)
    const [ready, setReady] = useState(false)
    const [traced, setTraced] = useState(false)
    const [entering, setEntering] = useState(false)
    const busy = usePreparation(preparingView)
    const phase = usePreparation((s) => s.weather?.phase ?? s.phase)
    const progress = usePreparation((s) => (s.weather ?? s).progress)
    const [l, b, r, u] = map.bounds
    const w = r - l,
        h = u - b
    const { bounds_min: lo, bounds_max: hi } = view
    const width = hi.x - lo.x,
        height = hi.y - lo.y
    const [size, setSize] = useState(0)
    const box = useRef<HTMLDivElement>(null)
    useLayoutEffect(() => {
        usePreparation.setState({ overview: true })
        return () => usePreparation.setState({ overview: false })
    }, [])
    useEffect(() => {
        const observer = new ResizeObserver(([{ contentRect: rect }]) => {
            setSize(Math.min(rect.width / width, rect.height / height) * 0.845)
        })
        observer.observe(box.current!)
        return () => observer.disconnect()
    }, [width, height])
    useEffect(() => {
        const canvas = photo.current!
        const lease = acquireAerial(map.url + map.file)
        let current = true
        void lease.ready.then(({ image }) => {
            if (!current) return
            canvas.width = image.width
            canvas.height = image.height
            const ctx = canvas.getContext('2d')
            if (!ctx) return done()
            // ImageBitmap shares the renderer's lower-left origin.
            ctx.setTransform(1, 0, 0, -1, 0, image.height)
            ctx.drawImage(image, 0, 0)
            setReady(true)
        }).catch(() => { if (current) done() })
        return () => {
            current = false
            lease.release()
        }
    }, [done, map])
    useEffect(() => {
        drawRoads(drawing.current!, view, map)
        // Keep the map visible while the 3D renderer compiles the first
        // frame. Leave a way out if an asset fails or CSS motion is blocked.
        const timer = window.setTimeout(done, 30000)
        const abort = new AbortController()
        for (const event of ['wheel', 'keydown', 'pointerdown'])
            window.addEventListener(event, done, { signal: abort.signal })
        return () => {
            window.clearTimeout(timer)
            abort.abort()
        }
    }, [done, map, view])
    useEffect(() => {
        if (!traced || busy || entering) return
        // Avoid revealing the progress dialog between two consecutive jobs.
        const timer = window.setTimeout(() => setEntering(true), 220)
        return () => window.clearTimeout(timer)
    }, [traced, busy, entering])
    const origin = (100 * (target.x - l)) / w + '% ' + (100 * (u - target.y)) / h + '%'
    return (
        <div
            className="aerial-reveal"
            ref={box}
            data-ready={ready && size > 0}
            data-entering={entering}
            onAnimationEnd={(e) => {
                if (e.animationName === 'aerial-trace') setTraced(true)
                if (e.animationName === 'aerial-leave') done()
            }}
        >
            <div
                className="aerial-frame"
                style={{
                    width: size * w,
                    height: size * h,
                    marginLeft: size * (l - (hi.x + lo.x) / 2),
                    marginTop: size * ((hi.y + lo.y) / 2 - u),
                    transformOrigin: origin,
                }}
            >
                <canvas aria-hidden="true" ref={photo} className="aerial-photo" />
                <canvas
                    className="aerial-roads"
                    aria-hidden="true"
                    ref={drawing}
                    style={{ '--origin': origin } as React.CSSProperties}
                />
            </div>
            <strong>{title}</strong>
            {traced && busy && !entering && (
                <div className="aerial-progress">
                    {t(phase)}
                    {progress !== undefined && <span>{progress}%</span>}
                </div>
            )}
            <AerialCredit map={map} />
            <button onClick={done}>
                {t('Skip overview')}
                <ArrowRight size={14} />
            </button>
        </div>
    )
}

export function AerialOverview({
    map,
    view,
    title,
    target,
}: {
    map?: ProjectMap
    view?: NetworkView
    title?: string
    target?: Vec3
}) {
    const mode = useUI((s) => s.mode)
    const [finished, setFinished] = useState(
        () =>
            !usePreferences.getState().satellite ||
            mode !== 'simulate' ||
            reduceMotion.matches ||
            new URLSearchParams(location.search).has('session'),
    )
    const [done] = useState(() => () => setFinished(true))
    useEffect(() => {
        if (mode !== 'simulate') done()
    }, [mode, done])
    if (finished || !map || !view || !target || !title || mode !== 'simulate') return null
    return <Reveal map={map} view={view} title={title} target={target} done={done} />
}

export function MapAttribution({ map }: { map: ProjectMap }) {
    const street = useCamera((s) => s.street)
    const enabled = usePreferences((s) => street ? s.satellite3d : s.satellite)
    if (!enabled) return null
    return street
        ? <span className="terrain-credit">{map.credit}</span>
        : <AerialCredit map={map} />
}
