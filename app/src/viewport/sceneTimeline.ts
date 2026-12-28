import { AnimationMixer, type AnimationClip, type Object3D } from 'three'

// Only clips explicitly named by the author run as scenic animation.
// Seek from absolute simulation time so a paused session, a late observer,
// a backward replay seek and a reloaded scene agree on every object's pose.
export function sceneTimeline(root: Object3D, clips: AnimationClip[]) {
    const names = root.userData.movaraTimeline
    if (!Array.isArray(names)) return
    const selected = clips.filter((clip) => names.includes(clip.name) && clip.duration > 0)
    if (!selected.length) return
    const mixer = new AnimationMixer(root)
    for (const clip of selected) mixer.clipAction(clip).play()
    let previous = NaN
    return {
        seek(time: number) {
            if (previous === time || !Number.isFinite(time)) return
            previous = time
            mixer.setTime(Math.max(time, 0))
        },
        dispose() {
            mixer.stopAllAction()
            mixer.uncacheRoot(root)
        },
    }
}
