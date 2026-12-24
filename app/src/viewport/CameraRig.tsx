import { useLayoutEffect, useMemo, useRef } from 'react'
import { useFrame, useThree } from '@react-three/fiber'
import { CameraControls, CameraControlsImpl } from '@react-three/drei/core/CameraControls.js'
import { MathUtils, OrthographicCamera, PerspectiveCamera, Vector3 } from 'three'
import { toThree } from '@/lib/coords'
import { frameBuffer } from '@/store/frameBuffer'
import { useUI } from '@/store/uiStore'
import { readouts, useCamera } from '@/store/camera'
import { actorPose, sampleForRender } from './pose'
import type { MapProps } from './RoadNetworkMesh'

const fov = 52,
    tangent = Math.tan(MathUtils.degToRad(fov / 2))
const { SCREEN_PAN, ROTATE, NONE, DOLLY } = CameraControlsImpl.ACTION
const pitch = (d: number) =>
    1.33 * (1 - MathUtils.smoothstep(Math.log(d), Math.log(3), Math.log(335)))
export function makePerspective() {
    return new PerspectiveCamera(fov, 1, 0.08, 20000)
}
const up = new Vector3(0, 1, 0)
export function cameraBookmark(origin?: Vector3) {
    return {
        origin,
        eye: new Vector3(),
        target: new Vector3(),
        bias: 0,
        manualDistance: 0,
        ready: false,
        moving: false,
    }
}
export function CameraRig({
    bookmark,
    view,
    center,
    perspective,
}: MapProps & {
    bookmark: ReturnType<typeof cameraBookmark>
    perspective: PerspectiveCamera
}) {
    const mode = useCamera((s) => s.view)
    const explicit = useCamera((s) => s.target === 'look')
    const request = useCamera((s) => s.request)
    const flatMap = useCamera((s) => s.projection === '2d')
    const ortho = mode === 'ortho'
    const follow = mode === 'chase' || mode === 'hood'
    const controls = useRef<CameraControls>(null)
    const state = useMemo(
        () => ({
            flat: new OrthographicCamera(-1, 1, 1, -1, 0.1, 20000),
            point: new Vector3(),
            look: new Vector3(),
            eye: new Vector3(),
            forward: new Vector3(),
            last: new Vector3(),
            motion: new Vector3(),
            adjusting: false,
            manualDistance: 0,
            bias: 0,
            following: false,
            first: true,
            request,
            // A new project starts fitted. Resizing a side panel preserves user navigation.
        }),
        [],
    )
    const { flat } = state
    const size = useThree((s) => s.size),
        set = useThree((s) => s.set)
    useLayoutEffect(() => {
        const ratio = size.width / Math.max(1, size.height)
        perspective.aspect = ratio
        perspective.updateProjectionMatrix()
        set({ camera: ortho ? flat : perspective })
    }, [set, perspective, flat, ortho, size])
    useLayoutEffect(() => {
        state.bias = 0
        state.manualDistance = 0
    }, [state, flatMap, ortho])
    useLayoutEffect(() => {
        const c = controls.current
        if (!c || (!state.first && state.request === request)) return
        state.request = request
        if (state.first && bookmark.ready) {
            c.setLookAt(...bookmark.eye.toArray(), ...bookmark.target.toArray(), false)
            c.update(0)
            state.bias = bookmark.bias
            state.manualDistance = bookmark.manualDistance
            state.first = false
            return
        }
        const p = state.point.set(0, 0, 0)
        const { entityId, junctionId } = useUI.getState()
        const { target: destination, point: requested, distance: range } = useCamera.getState()
        const look = useCamera.getState().lookAt
        if (destination === 'look' && look) {
            const eye = toThree(look.eye).sub(center)
            const aim = toThree(look.target).sub(center)
            // An explicit world pose may look horizontally or up at a landmark.
            c.minDistance = 0.01
            c.maxDistance = Infinity
            c.maxPolarAngle = Math.PI - 0.0001
            c.setLookAt(...eye.toArray(), ...aim.toArray(), false)
            c.update(0)
            state.bias = c.polarAngle - (flatMap ? 0 : pitch(c.distance))
            state.manualDistance = c.distance
            state.following = state.first = false
            return
        }
        if (!state.first && destination === 'north') {
            c.normalizeRotations()
            c.rotateAzimuthTo(0, true)
            return
        }
        const focus = !state.first && destination === 'focus'
        const point = focus
            ? (requested ??
              (junctionId !== undefined
                  ? view.junction_centers[junctionId]
                  : (frameBuffer.latest()?.snapshot.entities.find((e) => e.id === entityId)?.pose
                        .position ??
                    frameBuffer.latest()?.snapshot.hazards.find((h) => h.id === entityId)?.pose
                        .position)))
            : undefined
        if (point) toThree(point, p).sub(center)
        const { bounds_max: a, bounds_min: b } = view
        if (!point) toThree(a, p).lerp(toThree(b), 0.5).sub(center)
        const gutter = Math.min(0.34, 244 / size.width)
        const distance = point
            ? (range ??
              (junctionId === undefined ? 18 : useUI.getState().mode === 'traffic' ? 94 : 57))
            : (Math.max((a.x - b.x) / (perspective.aspect * (1 - 2 * gutter)), a.y - b.y, 20) *
                  0.57) /
              tangent
        state.bias = 0
        // Keep the south approach visible above the cycle editor on focus.
        if (
            focus &&
            point &&
            ortho &&
            junctionId !== undefined &&
            useUI.getState().mode === 'traffic'
        ) {
            p.z += distance * 2 * tangent * Math.min(0.2, 112 / size.height)
        }
        const polar = ortho ? 0.0001 : pitch(distance)
        c.setLookAt(
            p.x,
            p.y + distance * Math.cos(polar),
            p.z + distance * Math.sin(polar),
            p.x,
            p.y,
            p.z,
            !state.first,
        )
        state.first = false
        state.following = false
    }, [center, view, state, request, ortho, perspective])
    useFrame(({ clock }, dt) => {
        const c = controls.current
        if (!c) return
        const { point, eye, look, forward } = state
        const sample = follow && sampleForRender(clock.elapsedTime)
        const pose = sample && actorPose(sample, center, point, useUI.getState().entityId)
        c.enabled = !pose
        if (pose) {
            const hood = mode === 'hood'
            const light = pose.kind === 'Pedestrian' || pose.kind === 'Cyclist'
            const alpha = MathUtils.damp(0, 1, hood ? 19 : 9, dt)
            forward.set(Math.cos(pose.yaw), -Math.sin(pose.pitch), -Math.sin(pose.yaw)).normalize()
            eye.copy(point)
                .addScaledVector(forward, hood ? 0.72 : light ? -4.1 : -8.6)
                .addScaledVector(up, hood ? 1.47 : light ? 2.35 : 4.45)
            look.copy(point)
                .addScaledVector(forward, hood ? 12 : light ? 1 : 4.1)
                .addScaledVector(up, hood ? 0.72 : 0.77)
            // Damp the relative camera offset, not the car's translation. A hood camera must
            // stay on the vehicle even at high speed or when the renderer skips a frame.
            const shift = state.motion.subVectors(point, state.last)
            state.last.copy(point)
            if (!state.following || shift.lengthSq() > 100) shift.setScalar(0)
            const blend =
                perspective.position.distanceTo(eye) > 55 ? MathUtils.damp(0, 1, 13, dt) : alpha
            eye.lerp(point.copy(perspective.position).add(shift), 1 - blend)
            look.lerp(c.getTarget(point, false).add(shift), 1 - blend)
            c.setLookAt(eye.x, eye.y, eye.z, look.x, look.y, look.z, false)
            c.update(0)
            state.following = true
        } else if (!explicit) {
            if (state.following) {
                state.following = false
                state.bias = 0
                c.dollyTo(22, true)
            }
            // Limit the orbit, leaving the controls' pending pan/dolly target intact.
            c.maxPolarAngle = Math.min(
                flatMap ? 0.65 : 1.42,
                Math.acos(Math.min(1, 0.85 / c.distance)),
            )
            if (ortho) {
                c.polarAngle = 0.0001
                c.azimuthAngle = 0
                c.getTarget(point, false)
                flat.position.copy(point).addScaledVector(up, 5000)
                flat.rotation.set(-Math.PI / 2, 0, 0)
                // R3F uses CSS pixels for the orthographic frustum.
                flat.left = -size.width / 2
                flat.right = size.width / 2
                flat.top = size.height / 2
                flat.bottom = -size.height / 2
                flat.zoom = size.height / (2 * tangent * c.distance)
                flat.updateProjectionMatrix()
            } else if (!state.adjusting) {
                const tilt = flatMap ? 0 : pitch(c.distance)
                if (state.manualDistance) {
                    const ratio = c.distance / state.manualDistance
                    state.bias *= Math.min(1, 1 / ratio, ratio)
                    state.manualDistance = c.distance
                }
                const target = MathUtils.clamp(tilt + state.bias, 0.0001, c.maxPolarAngle)
                c.polarAngle = MathUtils.damp(c.polarAngle, target, 4.2, Math.min(dt, 0.1))
            }
        }
        if (!pose && c.polarAngle > c.maxPolarAngle) {
            c.polarAngle = c.maxPolarAngle
            c.update(0)
        }
        c.getPosition(bookmark.eye, false)
        c.getTarget(bookmark.target, false)
        // Orthographic zoom changes the orbit radius even when the eye is stationary.
        bookmark.moving =
            !pose &&
            (c.getPosition(state.eye, true).distanceToSquared(bookmark.eye) > 1e-5 ||
                c.getTarget(state.look, true).distanceToSquared(bookmark.target) > 1e-5)
        bookmark.bias = state.bias
        bookmark.manualDistance = state.manualDistance
        bookmark.ready = true
        // Hysteresis keeps assets mounted through small oscillations near the boundary.
        const { street, projection } = useCamera.getState()
        const height = c.distance * Math.cos(c.polarAngle)
        const next =
            !!pose ||
            projection === '3d' ||
            (projection === 'auto' && height < (street ? 280 : 220))
        if (street !== next) useCamera.setState({ street: next })

        const needle = readouts.needle,
            scale = readouts.scale
        if (needle) {
            const bearing = ortho ? 0 : c.azimuthAngle
            const transform = 'rotate(' + bearing.toFixed(4) + 'rad)'
            if (needle.style.transform !== transform) needle.style.transform = transform
        }
        if (scale) {
            const visible = !pose && (!next || height > 150)
            scale.style.opacity = visible ? '1' : '0'
            if (visible) {
                const metres = ortho ? 1 / flat.zoom : (2 * tangent * c.distance) / size.height
                const span = metres * 100
                const magnitude = 10 ** Math.floor(Math.log10(span))
                const value =
                    (span >= 5 * magnitude ? 5 : span >= 2 * magnitude ? 2 : 1) * magnitude
                const text = Number(value.toPrecision(2)) + ' m'
                if (scale.textContent !== text) scale.textContent = text
                scale.style.width = (value / metres).toFixed(2) + 'px'
            }
        }
        // Precision at road level scales with near / distance². Keep a useful
        // depth range when zooming out instead of retaining the hood near plane.
        const near = pose
            ? 0.08
            : MathUtils.clamp(
                  (perspective.position.y + center.y - view.bounds_max.z) * 0.06,
                  0.08,
                  200,
              )
        if (Math.abs(near - perspective.near) > 0.0001) {
            perspective.near = near
            perspective.updateProjectionMatrix()
        }
    }, -0.5)
    return (
        <CameraControls
            makeDefault
            camera={perspective}
            ref={controls}
            smoothTime={0.22}
            draggingSmoothTime={0.065}
            minPolarAngle={0.0001}
            maxPolarAngle={
                explicit ? Math.PI - 0.0001 : follow ? Math.PI - 0.01 : flatMap ? 0.65 : 1.42
            }
            minDistance={explicit ? 0.01 : 4}
            maxDistance={
                explicit
                    ? Infinity
                    : Math.max(
                          180,
                          Math.hypot(
                              view.bounds_max.x - view.bounds_min.x,
                              view.bounds_max.y - view.bounds_min.y,
                          ) * Math.max(4, (5 * size.height) / Math.max(1, size.width)),
                      )
            }
            mouseButtons={{
                left: SCREEN_PAN,
                right: ortho ? NONE : ROTATE,
                middle: SCREEN_PAN,
                wheel: DOLLY,
            }}
            onControlStart={() => {
                if (explicit) useCamera.setState({ target: null })
                state.adjusting = controls.current?.currentAction === ROTATE
            }}
            onControl={() => {
                if (controls.current?.currentAction === ROTATE) state.adjusting = true
            }}
            onControlEnd={() => {
                const c = controls.current
                if (state.adjusting && c) {
                    state.bias = c.polarAngle - (flatMap ? 0 : pitch(c.distance))
                    state.manualDistance = c.distance
                }
                state.adjusting = false
            }}
        />
    )
}
