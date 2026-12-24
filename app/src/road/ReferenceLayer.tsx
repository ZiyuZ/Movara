import { useLayoutEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { type Vector3, SRGBColorSpace } from 'three'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import { Numeric } from '@/traffic/Fields'
import { navigate } from '@/store/camera'
import { loadReference, terrainProfile, type Reference } from './reference'
import type { RoadEditor } from './useRoad'
export function ReferenceLayer({
    layer: r,
    center,
    z,
    street,
}: {
    layer: Reference
    center: Vector3
    z: number
    street: boolean
}) {
    if (!r.visible) return null
    const { data } = r
    if (street && 'canvas' in data) return null
    return (
        <group
            position={[r.x - center.x, (street ? r.datum : z - 0.5) - center.y, center.z - r.y]}
            rotation-y={(r.rotation * Math.PI) / 180}
        >
            {'canvas' in data ? (
                <mesh rotation-x={-Math.PI / 2} renderOrder={-1}>
                    <planeGeometry args={[r.width, r.height]} />
                    <meshBasicMaterial
                        transparent
                        opacity={r.opacity}
                        depthWrite={false}
                        toneMapped={false}
                    >
                        <canvasTexture
                            attach="map"
                            args={[data.canvas]}
                            colorSpace={SRGBColorSpace}
                        />
                    </meshBasicMaterial>
                </mesh>
            ) : (
                <points scale={[r.width, street ? 1 : 0, r.height]}>
                    <bufferGeometry>
                        <bufferAttribute attach="attributes-position" args={[data.positions, 3]} />
                        <bufferAttribute attach="attributes-color" args={[data.colors, 3]} />
                    </bufferGeometry>
                    <pointsMaterial
                        vertexColors
                        sizeAttenuation={false}
                        size={2}
                        transparent
                        opacity={r.opacity}
                        depthWrite={false}
                    />
                </points>
            )}
        </group>
    )
}
export function ReferencePanel({ editor }: { editor: RoadEditor }) {
    const { t } = useTranslation(),
        input = useRef<HTMLInputElement>(null)
    const [error, show] = useState(''),
        [busy, setBusy] = useState(false)
    const token = useRef(0)
    useLayoutEffect(
        () => () => {
            token.current++
        },
        [],
    )
    const r = editor.reference
    const update = (part: Partial<Reference>) => {
        if (r) editor.setReference({ ...r, ...part })
    }
    async function load(f: File) {
        const task = ++token.current
        setBusy(true)
        show('')
        try {
            const next = await loadReference(f)
            if (task === token.current) editor.setReference(next)
        } catch (e) {
            if (task === token.current)
                show(
                    e instanceof Error && e.message === 'Reference too large'
                        ? t('Reference too large')
                        : t('Check reference format'),
                )
        } finally {
            if (task === token.current) setBusy(false)
        }
    }
    const points = r && editor.road && terrainProfile(r, editor.road)
    return (
        <details className="reference-panel traffic-fields road-fields">
            <summary>
                {t('Reference layer')}
                {r ? ' · 1' : ''}
            </summary>
            <input
                hidden
                ref={input}
                type="file"
                accept=".jpg,.jpeg,.webp,.png,.tiff,.tif,.xyz,.ply"
                onChange={(e) => {
                    const f = e.target.files?.[0]
                    if (f) void load(f)
                    e.target.value = ''
                }}
            />
            <Button
                variant="outline"
                size="xs"
                disabled={busy}
                onClick={() => input.current?.click()}
            >
                {t('Open reference')}
            </Button>
            <p className="field-note">{t('Reference help')}</p>
            {error && <span className="text-destructive">{error}</span>}
            {r && (
                <>
                    <label>
                        <span className="truncate" title={r.name}>
                            {r.name}
                        </span>
                        <Switch
                            checked={r.visible}
                            onCheckedChange={(visible) => update({ visible })}
                        />
                    </label>
                    {(['x', 'y'] as const).map((key) => (
                        <Numeric
                            key={key}
                            label={key.toUpperCase()}
                            value={r[key]}
                            min={-1e8}
                            max={1e8}
                            step={0.1}
                            unit="m"
                            set={(v) => update({ [key]: v })}
                        />
                    ))}
                    <Numeric
                        label={t('Width')}
                        value={r.width}
                        min={1}
                        max={1e6}
                        step={0.5}
                        unit="m"
                        set={(width) => update({ width, height: (r.height * width) / r.width })}
                    />
                    <Numeric
                        label={t('Rotation')}
                        value={r.rotation}
                        min={-360}
                        max={360}
                        step={0.5}
                        unit="°"
                        set={(rotation) => update({ rotation })}
                    />
                    <Numeric
                        label={t('Opacity')}
                        value={Math.round(r.opacity * 100)}
                        max={100}
                        unit="%"
                        set={(v) => update({ opacity: v / 100 })}
                    />
                    {(!('canvas' in r.data) || r.data.heights) && (
                        <Numeric
                            label={t('Z offset')}
                            min={-10000}
                            max={10000}
                            step={0.1}
                            unit="m"
                            value={r.datum}
                            set={(datum) => update({ datum })}
                        />
                    )}
                    {'canvas' in r.data && r.data.heights && (
                        <>
                            <p className="field-note">{t('Terrain help')}</p>
                            {points && (
                                <p className="field-note font-mono">
                                    {points.map((p) => p[1]).join(' · ')} m
                                </p>
                            )}
                            <Button
                                size="xs"
                                variant="outline"
                                disabled={!points || editor.pending || editor.road?.read_only}
                                onClick={() => {
                                    if (points && editor.road)
                                        editor.submit([
                                            { kind: 'road_profile', id: editor.road.id, points },
                                        ])
                                }}
                            >
                                {t('Sample elevations')}
                            </Button>
                        </>
                    )}
                    <div className="flex flex-wrap gap-1 mt-1">
                        <Button
                            size="xs"
                            variant="outline"
                            onClick={() =>
                                navigate(
                                    'focus',
                                    { x: r.x, y: r.y, z: 0 },
                                    Math.max(r.width, r.height),
                                )
                            }
                        >
                            {t('Focus selection')}
                        </Button>
                        <Button
                            size="xs"
                            variant="ghost"
                            onClick={() => editor.setReference(undefined)}
                        >
                            {t('Remove layer')}
                        </Button>
                    </div>
                </>
            )}
        </details>
    )
}
