// File catalogue shared by the build, tour preloader and on-demand 3D layer.
// Keep this module free of renderer imports so it can run before the first street view.
import type { VehicleBody } from '@/generated'

export const species = ['Ash Medium', 'Oak Medium', 'Aspen Medium'] as const
const root = 'assets/cc0/'
const channels = (name: string) =>
    ['nor_gl', 'Rough', 'Diffuse'].map((c) => root + name + '_' + c + '.webp')
export const surfaces = {
    asphalt: channels('worn_asphalt'),
    paving: channels('concrete_pavement_02'),
    grass: channels('grass_ground'),
    wall: channels('concrete_wall_004'),
}
export const scanFiles = Object.values(surfaces).flat()
export const skyFiles = ['urban_street_01.hdr', 'venice_sunset.hdr'].map((x) => root + x)
export const propFiles = ['street_furniture.glb', 'wear.webp', 'wear_nr.webp'].map((x) => root + x)
export const treeFiles = species.map((_, i) => 'assets/trees/' + i + '.glb')

export const walkers = [
    ['asiaf01_g2', '#676a6d'],
    ['asiam01_g2', '#b38b36'],
    ['afrom01_g2', '#364963'],
    ['afrof01_g2', '#a34037'],
]
export const bundled = 'assets/cc0/actors/'
export const stockDetail = bundled + 'detail/'
const stock = (name: string) => bundled + name + '.glb'
const carla = (name: string) => 'assets/carla/' + name + '.glb'
export const carlaCars = ['bmwgrantourer', 'toyotaprius', 'audia2', 'citroenc3'].map(carla)
export const detailedCars = new Map(
    ['family-sedan', 'hatchback', 'suv'].map((name) => [stock(name), stock('detail/' + name)]),
)
export const defaults = {
    vehicles: [...detailedCars.keys()],
    pedestrians: walkers.map(([name]) => carla(name)),
    two_wheelers: [stock('city-bicycle')],
    animations: [],
    detail: undefined,
}

export const urbanModels: Record<
    Exclude<VehicleBody, 'Motorcycle' | 'ElectricMotorcycle'>,
    string
> = {
    CityBus: 'assets/cc0/actors/city-bus.glb',
    GarbageTruck: 'assets/cc0/actors/garbage-truck.glb',
    DeliveryVan: 'assets/cc0/actors/delivery-van.glb',
    Pickup: 'assets/cc0/actors/pickup-truck.glb',
    Estate: 'assets/cc0/actors/estate-car.glb',
    Taxi: 'assets/cc0/actors/city-taxi.glb',
    Mixer: 'assets/cc0/actors/cement-mixer-truck.glb',
    Ambulance: 'assets/cc0/actors/ambulance.glb',
}
