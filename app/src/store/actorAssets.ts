import { create } from 'zustand'
import type { AssetManifest } from '@/generated'
import { catalog } from '@/lib/actorCatalog'

export function actorPaths(manifest: AssetManifest) {
    const paths = (kind: keyof typeof catalog) =>
        catalog[kind].flatMap((name) =>
            manifest[kind].filter((s) => s.endsWith('/' + name + '.glb')).slice(0, 1),
        )
    const animations = paths('animations')
    return {
        animations,
        pedestrians: animations.length === catalog.animations.length ? paths('pedestrians') : [],
        vehicles: paths('vehicles'),
        two_wheelers: paths('two_wheelers'),
    }
}

// Session-local capabilities. Retain references to recognized files, never their
// bytes or the containing directory. The browser reads each GLB on first use.
export type ActorFolder = {
    paths: ReturnType<typeof actorPaths>
    files: Map<string, File>
}
export const useActorFolder = create<{ folder?: ActorFolder }>(() => ({}))
export function selectActorFolder(list: FileList) {
    const manifest: AssetManifest = {
        vehicles: [],
        two_wheelers: [],
        pedestrians: [],
        animations: [],
        scenes: {},
    }
    const files = new Map<string, File>()
    for (const file of list) {
        if (!file.name.endsWith('.glb')) continue
        const path = '/' + file.webkitRelativePath
        for (const kind of Object.keys(catalog) as (keyof typeof catalog)[]) {
            if (!path.includes('/' + kind + '/') || !catalog[kind].includes(file.name.slice(0, -4)))
                continue
            files.set(path, file)
            manifest[kind].push(path)
        }
    }
    const paths = actorPaths(manifest)
    if (!paths.vehicles.length && !paths.pedestrians.length && !paths.two_wheelers.length)
        return false
    useActorFolder.setState({ folder: { paths, files } })
    return true
}
