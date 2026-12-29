import { useLayoutEffect, useRef } from 'react'
import { CanvasTexture, SRGBColorSpace, type MeshBasicMaterial } from 'three'
import type { SignalMarker3D, TrafficSign } from '@/generated'
import { fitPanelFont } from './panelText'

export type SignFace = TrafficSign
export function staticFace(s: SignalMarker3D): SignFace | undefined {
    if (s.dynamic || s.stop_line) return
    return s.sign ?? undefined
}
type Face = SignFace | { kind: 'walk' | 'wait' | 'give_way_cn' | 'cycle_lamp' }
const cache = new Map<string, { texture: CanvasTexture; users: number; dispose: () => void }>()

const png = 'data:image/png;base64,'
const legend = (face: Face) =>
    face.kind === 'speed_limit' ? 'speed_limit:' + Math.round(face.mps * 3.6) : face.kind

/** The project may supply a print, never a remote URL or executable markup. */
export function signPrintSource(face: Face, prints?: Record<string, string>) {
    const source = prints?.[legend(face)]
    if (typeof source !== 'string' || source.length > 1_400_000 || !source.startsWith(png)) return
    try {
        const start = atob(source.slice(png.length, png.length + 32))
        if (!start.startsWith('\x89PNG\r\n\x1a\n\0\0\0\rIHDR') || start.length !== 24) return
        const header = new DataView(Uint8Array.from(start, (c) => c.charCodeAt(0)).buffer)
        const width = header.getUint32(16)
        if (width && width <= 2048 && width === header.getUint32(20)) return source
    } catch {
        // Malformed embedded graphics leave the standard sign intact.
    }
}

function artwork(face: Face) {
    const canvas = document.createElement('canvas')
    canvas.width = canvas.height = 512
    const ctx = canvas.getContext('2d')!
    ctx.translate(256, 256)
    const red = '#c71e2d',
        white = '#fcfdfc'
    function polygon(n: number, r: number, color: string) {
        ctx.beginPath()
        for (let i = 0; i < n; i++) {
            const a = (i * 2 * Math.PI) / n + (n === 3 ? Math.PI / 2 : Math.PI / 8)
            ctx.lineTo(r * Math.cos(a), r * Math.sin(a))
        }
        ctx.closePath()
        ctx.fillStyle = color
        ctx.fill()
    }
    function text(str: string, size: number, color: string) {
        ctx.fillStyle = color
        ctx.textAlign = 'center'
        const bounds = fitPanelFont(ctx, str, size, 370, '"Inter Variable",sans-serif', 900)
        ctx.fillText(str, 0, (bounds.actualBoundingBoxAscent - bounds.actualBoundingBoxDescent) / 2)
    }
    switch (face.kind) {
        case 'stop':
            polygon(8, 256, red)
            polygon(8, 248, white)
            polygon(8, 232, red)
            text('STOP', 155, white)
            break
        case 'give_way_cn':
        case 'yield':
            polygon(3, 256, red)
            polygon(3, 178, white)
            if (face.kind === 'give_way_cn') {
                ctx.translate(0, -14)
                text('让', 117, '#16191d')
            }
            break
        case 'speed_limit':
        case 'end_speed_limit':
            polygon(96, 256, face.kind === 'speed_limit' ? red : '#333b41')
            polygon(96, face.kind === 'speed_limit' ? 214 : 243, white)
            if (face.kind === 'speed_limit')
                text(String(Math.round(face.mps * 3.6)), 254, '#16191d')
            else {
                ctx.clip()
                ctx.rotate(-Math.PI / 4)
                ctx.fillStyle = '#272f37'
                for (let i = -2; i <= 2; i++) ctx.fillRect(-256, i * 29, 512, 16)
            }
            break
        case 'no_entry':
            polygon(96, 256, red)
            ctx.fillStyle = white
            ctx.fillRect(-174, -43, 348, 86)
            break
        case 'no_parking':
        case 'no_stopping':
            polygon(96, 256, red)
            polygon(96, 211, '#164ca2')
            ctx.rotate(Math.PI / 4)
            ctx.fillStyle = red
            ctx.fillRect(-230, -21, 460, 42)
            if (face.kind === 'no_stopping') ctx.fillRect(-21, -230, 42, 460)
            break
        case 'parking':
        case 'pedestrian_crossing':
            ctx.fillStyle = white
            ctx.fillRect(-256, -256, 512, 512)
            ctx.fillStyle = '#165aaa'
            ctx.fillRect(-242, -242, 484, 484)
            if (face.kind === 'parking') text('P', 398, white)
            else {
                ctx.fillStyle = white
                ctx.fill(new Path2D('M0 -200 L220 185 H-220 Z'))
                ctx.strokeStyle = '#161f34'
                ctx.lineWidth = 19
                ctx.lineCap = 'round'
                ctx.stroke(
                    new Path2D(
                        'M0 -36 L-21 36 L-70 114 M-21 36 L40 61 L56 112 M-63 -3 L0 -36 L21 13 L63 20',
                    ),
                )
                ctx.fillStyle = '#161f34'
                ctx.beginPath()
                ctx.arc(8, -70, 22, 0, Math.PI * 2)
                ctx.fill()
                for (let i = -2; i <= 2; i++) ctx.fillRect(62 * i - 19, 139, 38, 15)
            }
            break
        case 'cycle_lamp':
        case 'cycle_path':
        case 'keep_right':
        case 'straight_only':
            if(face.kind==='cycle_lamp'){
                polygon(64,256,'#06090d')
                ctx.scale(1.19,1.19)
            }else{
                polygon(96, 256, white)
                polygon(96, 242, '#165aaa')
            }
            ctx.fillStyle = white
            if (face.kind === 'cycle_path' || face.kind === 'cycle_lamp') {
                ctx.strokeStyle = white
                ctx.lineWidth = face.kind==='cycle_lamp'?23:16
                ctx.lineJoin = 'round'
                for (const x of [-108, 108]) {
                    ctx.beginPath()
                    ctx.arc(x, 47, 65, 0, Math.PI * 2)
                    ctx.stroke()
                }
                ctx.stroke(
                    new Path2D(
                        'M-108 47 L-52 -54 H71 L-2 47 H-108 M-2 47 L-68 -94 M-104 -94 H-36 M108 47 L58 -110 H106',
                    ),
                )
            } else {
                if (face.kind === 'keep_right') ctx.rotate((3 * Math.PI) / 4)
                ctx.fill(new Path2D('M-38 157 V-42 H-117 L0 -180 L117 -42 H38 V157 Z'))
            }
            break
        case 'flashing_yellow':
            polygon(96, 256, '#151a1e')
            polygon(96, 232, '#ffba12')
            text('!', 320, '#16191d')
            break
        case 'walk':
        case 'wait': {
            ctx.fillStyle = '#06090d'
            ctx.fillRect(-256, -256, 512, 512)
            const walk = face.kind === 'walk'
            ctx.strokeStyle = ctx.fillStyle = 'white'
            ctx.beginPath()
            ctx.arc(walk ? 35 : 0, -164, 43, 0, Math.PI * 2)
            ctx.fill()
            ctx.lineCap = ctx.lineJoin = 'round'
            function line(width: number, ...points: number[]) {
                ctx.lineWidth = width
                ctx.beginPath()
                for (let i = 0; i < points.length; i += 2) ctx.lineTo(points[i], points[i + 1])
                ctx.stroke()
            }
            line(74, walk ? 12 : 0, -72, walk ? -19 : 0, 30)
            for (const side of [-1, 1]) {
                if (walk) {
                    line(34, 10, -74, side * 68, -44 + side * 20, side * 125, 14)
                    line(46, -16, 28, side * 50 - 20, 110, side * 112, 195)
                } else {
                    line(36, 0, -72, side * 70, -62, side * 70, 50)
                    line(48, side * 27, 25, side * 27, 192)
                }
            }
        }
    }
    return canvas
}
const thumbnails = new Map<string, string>()
export function thumbnail(face: SignFace) {
    const k = JSON.stringify(face)
    const previous = thumbnails.get(k)
    if (previous) return previous
    const canvas = document.createElement('canvas')
    canvas.width = canvas.height = 80
    canvas.getContext('2d')!.drawImage(artwork(face), 0, 0, 80, 80)
    const src = canvas.toDataURL()
    if (thumbnails.size > 180) thumbnails.clear()
    thumbnails.set(k, src)
    return src
}
function draw(face: Face, source?: string) {
    const texture = new CanvasTexture(artwork(face))
    texture.colorSpace = SRGBColorSpace
    texture.anisotropy = 4
    const image = source ? new Image() : undefined
    if (image && source) {
        // Keep the stock sign visible until the project print has decoded.
        image.onload = () => {
            const canvas = document.createElement('canvas')
            canvas.width = canvas.height = 512
            const ctx = canvas.getContext('2d')
            if (!ctx) return
            ctx.drawImage(image, 0, 0, canvas.width, canvas.height)
            texture.image = canvas
            texture.needsUpdate = true
            image.onload = null
        }
        image.src = source
    }
    return {
        texture,
        users: 0,
        dispose() {
            if (image) image.onload = null
            texture.dispose()
        },
    }
}

// Allocate only after commit. Shared faces live as long as the last mounted sign.
export function FaceMaterial({ face, prints }: { face: Face; prints?: Record<string, string> }) {
    const ref = useRef<MeshBasicMaterial>(null)
    const source = signPrintSource(face, prints)
    const key = legend(face) + (source ?? '')
    useLayoutEffect(() => {
        const item = cache.get(key) ?? draw(face, source)
        cache.set(key, item)
        item.users++
        const material = ref.current!
        material.map = item.texture
        material.needsUpdate = true
        return () => {
            if (--item.users === 0) {
                item.dispose()
                cache.delete(key)
            }
        }
    }, [key])
    return <meshBasicMaterial ref={ref} toneMapped={false} alphaTest={0.4} />
}
