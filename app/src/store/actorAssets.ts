import { create } from 'zustand'
import type { AssetManifest, EntitySnapshot, VehicleBody } from '@/generated'
import { catalog } from '@/lib/actorCatalog'

export const passat = 'volkswagen_passat_b5.glb'

export function actorPaths(manifest: AssetManifest) {
    const paths = (kind: keyof typeof catalog) =>
        catalog[kind].flatMap((name) =>
            manifest[kind].filter((s) => s.endsWith('/' + name + '.glb')).slice(0, 1),
        )
    const animations = paths('animations')
    return {
        animations,
        detail: manifest.vehicles.find((path) => path.endsWith('/' + passat)),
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
        if (file.name === passat && path.includes('/vehicles/')) {
            files.set(path, file)
            manifest.vehicles.push(path)
            continue
        }
        for (const kind of Object.keys(catalog) as (keyof typeof catalog)[]) {
            if (!path.includes('/' + kind + '/') || !catalog[kind].includes(file.name.slice(0, -4)))
                continue
            files.set(path, file)
            manifest[kind].push(path)
        }
    }
    const paths = actorPaths(manifest)
    if (
        !paths.detail &&
        !paths.vehicles.length &&
        !paths.pedestrians.length &&
        !paths.two_wheelers.length
    )
        return false
    useActorFolder.setState({ folder: { paths, files } })
    return true
}

export const finishes = [
    ['Ice silver', '#abbfd4'],
    ['Ocean blue', '#36597b'],
    ['Pearl white', '#e6e5df'],
    ['Garnet red', '#a32332'],
    ['Titanium grey', '#575c62'],
    ['Midnight blue', '#253548'],
    ['Champagne', '#b3a698'],
] as const

// The local or bundled library can change while a run is live. A visual choice
// never changes the simulation vehicle, footprint, or authority.
export const useFleet = create<{
    vehicles: string[]
    detail?: string
    preferred?: string
    paint: number
}>(() => ({ vehicles: [], paint: 0 }))

export function vehicleModel(vehicles: string[], id: number) {
    const { preferred, detail } = useFleet.getState()
    return preferred && (preferred === detail || vehicles.includes(preferred))
        ? preferred
        : vehicles[(id - 1) % vehicles.length]
}

export function motorcycle(body?: VehicleBody) {
    return body === 'Motorcycle' || body === 'ElectricMotorcycle'
}

const urbanModels: Record<Exclude<VehicleBody, 'Motorcycle' | 'ElectricMotorcycle'>, string> = {
    CityBus: 'assets/cc0/actors/city-bus.glb',
    GarbageTruck: 'assets/cc0/actors/garbage-truck.glb',
    DeliveryVan: 'assets/cc0/actors/delivery-van.glb',
    Pickup: 'assets/cc0/actors/pickup-truck.glb',
    Estate: 'assets/cc0/actors/estate-car.glb',
    Taxi: 'assets/cc0/actors/city-taxi.glb',
    Mixer: 'assets/cc0/actors/cement-mixer-truck.glb',
    Ambulance: 'assets/cc0/actors/ambulance.glb',
}

export function vehiclePath(e: EntitySnapshot) {
    if (e.vehicle_body && !motorcycle(e.vehicle_body)) return urbanModels[e.vehicle_body]
    const { vehicles } = useFleet.getState()
    return e.kind === 'EgoVehicle'
        ? vehicleModel(vehicles, e.id)
        : vehicles[(e.id - 1) % vehicles.length]
}
