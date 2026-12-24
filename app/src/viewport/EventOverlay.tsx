import { useEffect } from 'react'
import { useThree } from '@react-three/fiber'
import { DoubleSide, Plane, Raycaster, Vector2, Vector3 } from 'three'
import { useTranslation } from 'react-i18next'
import { toMovara, toThree } from '@/lib/coords'
import { usePlacement } from '@/events/placement'
import { leaves } from '@/events/model'
import type { Trigger } from '@/generated'
import { MapLabel } from './Labels'

export function EventOverlay({ center }: { center: Vector3 }) {
    const { t } = useTranslation()
    const { event, picking } = usePlacement()
    const get = useThree((s) => s.get)
    useEffect(() => {
        if (!picking) return
        const canvas = get().gl.domElement
        const cursor = canvas.style.cursor
        canvas.style.cursor = 'crosshair'
        let down: PointerEvent | undefined
        function start(e: PointerEvent) {
            down = e
        }
        function click(e: MouseEvent) {
            e.stopImmediatePropagation()
            if (
                !down ||
                e.button !== 0 ||
                Math.hypot(e.clientX - down.clientX, e.clientY - down.clientY) > 4
            )
                return
            const rect = canvas.getBoundingClientRect()
            const mouse = new Vector2(
                (2 * (e.clientX - rect.left)) / rect.width - 1,
                1 - (2 * (e.clientY - rect.top)) / rect.height,
            )
            const ray = new Raycaster()
            ray.setFromCamera(mouse, get().camera)
            const road = get().scene.getObjectByName('road-bed')
            const hit =
                (road && ray.intersectObject(road, false)[0]?.point) ??
                ray.ray.intersectPlane(new Plane(new Vector3(0, 1, 0), center.y), new Vector3())
            if (hit) usePlacement.getState().place?.(toMovara(hit.add(center)))
        }
        canvas.addEventListener('pointerdown', start, true)
        canvas.addEventListener('click', click, true)
        return () => {
            canvas.style.cursor = cursor
            canvas.removeEventListener('pointerdown', start, true)
            canvas.removeEventListener('click', click, true)
        }
    }, [get, picking, center])
    if (!event) return null
    const hazard = 'SpawnHazard' in event.action ? event.action.SpawnHazard : null
    return (
        <>
            {leaves(event.trigger).map((tr, i) => (
                <ZonePreview key={i} tr={tr} center={center} />
            ))}
            {hazard?.pose && (
                <MapLabel
                    position={toThree(hazard.pose.position).sub(center)}
                    className="event-pin rounded-sm border border-white bg-amber-700 px-1.5 py-0.5 text-white"
                    label={'◆ ' + t(hazard.kind)}
                />
            )}
        </>
    )
}
function ZonePreview({ tr, center }: { tr: Trigger; center: Vector3 }) {
    const { t } = useTranslation()
    const zone =
        tr === 'Manual'
            ? null
            : 'EnterZone' in tr
              ? tr.EnterZone
              : 'LeaveZone' in tr
                ? tr.LeaveZone
                : null
    const shape = zone?.shape
    const circle = shape && 'Circle' in shape ? shape.Circle : undefined
    const rect = shape && 'OrientedRectangle' in shape ? shape.OrientedRectangle : undefined
    const position = circle?.center ?? rect?.center
    const anchor =
        position &&
        toThree({
            ...position,
            z: zone?.z_range ? (zone.z_range[0] + zone.z_range[1]) / 2 : 0,
        }).sub(center)

    const tint = '#00b7be'
    return (
        <>
            {anchor && (
                <group position={anchor} rotation-y={rect?.yaw ?? 0}>
                    <mesh rotation-x={-Math.PI / 2} renderOrder={84}>
                        {circle ? (
                            <circleGeometry args={[circle.radius_m, 96]} />
                        ) : (
                            rect && (
                                <planeGeometry
                                    args={[2 * rect.half_extents.x, 2 * rect.half_extents.y]}
                                />
                            )
                        )}
                        <meshBasicMaterial
                            color={tint}
                            opacity={0.28}
                            transparent
                            depthWrite={false}
                            depthTest={false}
                            side={DoubleSide}
                        />
                    </mesh>
                    {circle && (
                        <mesh rotation-x={-Math.PI / 2} renderOrder={85}>
                            <ringGeometry args={[circle.radius_m * 0.977, circle.radius_m, 96]} />
                            <meshBasicMaterial
                                color={tint}
                                transparent
                                depthWrite={false}
                                depthTest={false}
                            />
                        </mesh>
                    )}
                </group>
            )}
            {anchor && (
                <MapLabel
                    position={anchor}
                    className="event-pin rounded-sm bg-teal-800 px-1.5 py-0.5 text-white"
                    label={t('Trigger zone')}
                />
            )}
        </>
    )
}
