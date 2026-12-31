import { motorcycle } from '@/store/actorAssets'
import { reduceMotion } from '@/lib/reveal'
import { useLayoutEffect, useMemo, useRef } from 'react'
import { useFrame, useThree } from '@react-three/fiber'
import { CameraControls, CameraControlsImpl } from '@react-three/drei/core/CameraControls.js'
import { MathUtils, OrthographicCamera, PerspectiveCamera, Spherical, Vector3 } from 'three'
import { toThree } from '@/lib/coords'
import { frameBuffer } from '@/store/frameBuffer'
import { useUI } from '@/store/uiStore'
import { currentSequence, readouts, trackEntity, useCamera } from '@/store/camera'
import { settled } from '@/store/viewport'
import { preparingView, usePreparation } from '@/store/loading'
import { actorPose, angle, followEye, sampleForRender } from './pose'
import type { CameraBuildings } from './cameraBuildings'
import { freeCamera } from './freeCamera'
import type { MapProps } from './RoadNetworkMesh'

const streetNear = 0.5,
    fov = 52,
    tangent = Math.tan(MathUtils.degToRad(fov / 2))
const { SCREEN_PAN, ROTATE, NONE, DOLLY } = CameraControlsImpl.ACTION
const pitch = (d: number) =>
    1.33 * (1 - MathUtils.smoothstep(Math.log(d), Math.log(3), Math.log(335)))
export function makePerspective() {
    return new PerspectiveCamera(fov, 1, streetNear, 20000)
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
        buildings: undefined as CameraBuildings | undefined,
    }
}
export function CameraRig({
    bookmark,
    warm,
    view,
    center,
    perspective,
}: MapProps & {
    bookmark: ReturnType<typeof cameraBookmark>
    warm: boolean
    perspective: PerspectiveCamera
}) {
    const mode = useCamera((s) => s.view)
    const explicit = useCamera((s) => s.target === 'look')
    const request = useCamera((s) => s.request)
    const flatMap = useCamera((s) => s.projection === '2d')
    const ortho = mode === 'ortho'
    const follow = mode === 'chase' || mode === 'hood'
    const flying = mode === 'fly'
    const flight = useMemo(freeCamera, [])
    const canvas = useThree((s) => s.gl.domElement)
    useLayoutEffect(() => flight.attach(canvas), [canvas, flight])
    const controls = useRef<CameraControls>(null)
    const state = useMemo(
        () => ({
            flat: new OrthographicCamera(-1, 1, 1, -1, 0.1, 20000),
            point: new Vector3(),
            look: new Vector3(),
            eye: new Vector3(),
            forward: new Vector3(),
            offset: new Vector3(),
            tracked: undefined as number | undefined,
            startOrbit: new Spherical(),
            orbit: new Spherical(),
            relative: false,
            startTarget: new Vector3(),
            transition: 0,
            interval: 1 / 60,
            actor: undefined as number | undefined,
            run: '',
            hood: false,
            time: 0,
            yaw: 0,
            heading: 0,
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
    useFrame((_, dt) => {
        const c = controls.current
        if (!c) return
        const { point, eye, look, forward } = state
        const tracking = useCamera.getState().tracking
        const sample = (follow || tracking !== undefined) && sampleForRender()
        const pose = follow && sample && actorPose(sample, center, point, useUI.getState().entityId)
        c.enabled = !pose && !flying
        let inMotion = false
        const sequence = currentSequence(useCamera.getState())
        if (sequence) {
            // Wait for the blocking street load, then advance once per
            // displayed frame. Hidden tabs should not skip entire shots.
            const loading = usePreparation.getState()
            if (warm && !document.hidden && settled() && !loading.overview && !preparingView(loading))
                sequence.advance(Math.min(dt, 0.15))
            toThree(sequence.eye, eye).sub(center)
            toThree(sequence.target, look).sub(center)
            c.setLookAt(eye.x, eye.y, eye.z, look.x, look.y, look.z, false)
            c.update(0)
            state.bias = c.polarAngle - pitch(c.distance)
            state.manualDistance = c.distance
            state.following = false
        } else if (flying) {
            c.getPosition(eye, false)
            c.getTarget(look, false)
            if (bookmark.ready) eye.copy(bookmark.eye)
            inMotion = flight.update(eye, look, eye.y + center.y, view.bounds_min.z - center.y, dt, bookmark.buildings)
            c.setLookAt(eye.x, eye.y, eye.z, look.x, look.y, look.z, false)
            c.update(0)
            state.bias = c.polarAngle - pitch(c.distance)
            state.manualDistance = c.distance
            state.following = false
        } else if (pose && warm && sample) {
            const hood = mode === 'hood'
            const light = pose.kind === 'Pedestrian' || pose.kind === 'Cyclist' || motorcycle(pose.actor?.vehicle_body)
            const time = sample.time
            const elapsed = time - state.time
            const actor = pose.id
            const switching =
                !state.following ||
                state.hood !== hood ||
                state.actor !== actor ||
                state.run !== sample.to.run_id
            if (switching) {
                c.getTarget(state.startTarget, false)
                state.startOrbit.setFromVector3(
                    eye.copy(perspective.position).sub(state.startTarget),
                )
                state.relative =
                    state.following && state.actor === actor && state.run === sample.to.run_id
                if (state.relative) state.startTarget.sub(point)
                state.interval = 1 / 60
                // A route may start hundreds of metres from an authored
                // pedestrian camera. Flying there at street height crosses
                // buildings. Start at the subject and ease local changes only.
                const cut =
                    (state.run !== '' && state.run !== sample.to.run_id) ||
                    (!state.following &&
                        ((sample.to.paused && !sample.to.tick) ||
                            state.startTarget.distanceTo(point) > state.startOrbit.radius * 3))
                state.transition = cut || reduceMotion.matches ? 1 : 0
                state.actor = actor
                state.hood = hood
                state.run = sample.to.run_id
            }
            // The hood is rigidly attached to the vehicle. For chase, integrate a
            // continuously turning heading over the exact time the car travelled.
            // Damping towards the end of each render step makes lag depend on FPS.
            if (hood || switching || elapsed < 0 || elapsed > 1) {
                state.heading = pose.yaw
            } else if (elapsed > 0) {
                const k = 9 * elapsed
                const turn = angle(state.yaw, pose.yaw, 1) - state.yaw
                const lag = angle(state.yaw, state.heading, 1) - state.yaw
                state.heading = pose.yaw + lag * Math.exp(-k) + (turn * Math.expm1(-k)) / k
            }
            state.yaw = pose.yaw
            state.time = time
            const yaw = state.heading
            followEye(eye, forward, point, yaw, pose.pitch, hood, light, pose.actor)
            look.copy(point)
                .addScaledVector(forward, hood ? 12 : light ? 1 : 4.1)
                .addScaledVector(up, hood ? eye.y - point.y - 0.75 : 0.77)
            if (state.transition < 1) {
                // Zoom at a continuous apparent scale. Interpolating world coordinates
                // sends most of the optical zoom and turn through the final few metres.
                const { startOrbit: start, orbit } = state
                const duration = start.radius > 55 ? 2.1 : 0.65
                if (!switching) {
                    // Ignore an isolated loading stall without stretching a flight
                    // into dozens of seconds on a consistently slow device.
                    const step = Math.min(dt, Math.max(0.06, state.interval * 1.6))
                    state.interval += (Math.min(dt, 0.25) - state.interval) * 0.3
                    state.transition = Math.min(1, state.transition + step / duration)
                }
                const t = MathUtils.smootherstep(state.transition, 0, 1)
                orbit.setFromVector3(eye.sub(look))
                const ratio = orbit.radius / Math.max(0.01, start.radius)
                const scale = ratio ** t
                orbit.radius = start.radius * scale
                orbit.theta = angle(start.theta, orbit.theta, t)
                orbit.phi = MathUtils.lerp(start.phi, orbit.phi, t)
                if (state.relative) look.sub(point)
                look.lerp(state.startTarget, (1 - t) * Math.min(1, scale))
                if (state.relative) look.add(point)
                eye.setFromSpherical(orbit).add(look)
            }
            c.setLookAt(eye.x, eye.y, eye.z, look.x, look.y, look.z, false)
            c.update(0)
            state.following = true
        } else if (!pose && !explicit) {
            const tracked = tracking !== undefined && sample && actorPose(sample, center, point, tracking)
            const locked = tracked && tracked.id === tracking
            if (tracking !== undefined && sample && !locked) trackEntity()
            if (state.following) {
                state.following = false
                if (!locked) {
                    state.bias = 0
                    c.dollyTo(22, true)
                }
            }
            if (locked) {
                // Ease only the initial framing offset. Once centered, use the
                // very same interpolated position as the actor, with no yaw lag.
                point.y += (tracked.actor?.height ?? 0) * 0.45
                if (state.tracked !== tracking) {
                    c.getTarget(state.offset, false).sub(point)
                    if (reduceMotion.matches) state.offset.setScalar(0)
                }
                state.offset.multiplyScalar(Math.exp(-10 * Math.min(dt, 0.1)))
                if (state.offset.lengthSq() < 1e-6) state.offset.setScalar(0)
                point.add(state.offset)
                c.moveTo(point.x, point.y, point.z, false)
                c.update(0)
                state.bias = c.polarAngle - (flatMap ? 0 : pitch(c.distance))
                state.manualDistance = c.distance
            }
            state.tracked = locked ? tracking : undefined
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
            } else if (!state.adjusting && !locked) {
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
        if (tracking === undefined) state.tracked = undefined
        if (!pose && c.polarAngle > c.maxPolarAngle) {
            c.polarAngle = c.maxPolarAngle
            c.update(0)
        }
        c.getPosition(bookmark.eye, false)
        c.getTarget(bookmark.target, false)
        // Orthographic zoom changes the orbit radius even when the eye is stationary.
        bookmark.moving = flying ? inMotion : pose
            ? !warm || state.transition < 1
            : (state.tracked !== undefined && state.offset.lengthSq() > 0) ||
              c.getPosition(state.eye, true).distanceToSquared(bookmark.eye) > 1e-5 ||
              c.getTarget(state.look, true).distanceToSquared(bookmark.target) > 1e-5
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
        // Keep the requested orbit intact. Once the wall is out of the way
        // the controls can return to their original radius without drift.
        let visibleDistance = c.distance
        if (next && !ortho && bookmark.buildings) {
            const orbiting = mode === 'perspective' && !explicit && !sequence
            bookmark.buildings.orbit(
                perspective.position,
                bookmark.target,
                orbiting ? 'free' : mode === 'chase',
                reduceMotion.matches ? 0 : dt,
            )
            if (!perspective.position.equals(bookmark.eye)) {
                perspective.lookAt(bookmark.target)
                visibleDistance = perspective.position.distanceTo(bookmark.target)
            }
            bookmark.eye.copy(perspective.position)
        } else bookmark.buildings?.reset()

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
                const metres = ortho ? 1 / flat.zoom : (2 * tangent * visibleDistance) / size.height
                const span = metres * 100
                const magnitude = 10 ** Math.floor(Math.log10(span))
                const value =
                    (span >= 5 * magnitude ? 5 : span >= 2 * magnitude ? 2 : 1) * magnitude
                const text = Number(value.toPrecision(2)) + ' m'
                if (scale.textContent !== text) scale.textContent = text
                scale.style.width = (value / metres).toFixed(2) + 'px'
            }
        }
        // A steady near plane keeps distant signs and facade layers separated.
        // Only an explicit close-up can put the target inside that plane.
        const altitude = perspective.position.y + center.y - view.bounds_max.z
        const clip = MathUtils.clamp(altitude * 0.06, streetNear, 200)
        const near = flying ? 0.12 : Math.min(clip, Math.max(0.001, visibleDistance * 0.25))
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
                explicit || flying ? Math.PI - 0.0001 : follow ? Math.PI - 0.01 : flatMap ? 0.65 : 1.42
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
                if (controls.current?.currentAction === SCREEN_PAN && useCamera.getState().tracking !== undefined)
                    trackEntity()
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
