# Street materials and lighting

Poly Haven publishes these assets under [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/).
See the [Poly Haven license](https://polyhaven.com/license).

| Source | Local files | Processing |
| --- | --- | --- |
| [Worn Asphalt](https://polyhaven.com/a/worn_asphalt) | `worn_asphalt_*.webp` | 1K diffuse, OpenGL normal and roughness maps converted to WebP |
| [Concrete Pavement 02](https://polyhaven.com/a/concrete_pavement_02) | `concrete_pavement_02_*.webp` | 1K diffuse, OpenGL normal and roughness maps converted to WebP |
| [Grass Ground](https://polyhaven.com/a/grass_ground) | `grass_ground_*.webp` | 1K diffuse, OpenGL normal and roughness maps converted to WebP |
| [Concrete Wall 004](https://polyhaven.com/a/concrete_wall_004) | `concrete_wall_004_*.webp` | 1K diffuse, OpenGL normal and roughness maps converted to WebP |
| [Urban Street 01](https://polyhaven.com/a/urban_street_01) | `urban_street_01.hdr` | Original 1K RGBE |
| [Venice Sunset](https://polyhaven.com/a/venice_sunset) | `venice_sunset.hdr` | Original 1K RGBE |
| [Modular Street Seating](https://polyhaven.com/a/modular_street_seating) | `street_furniture.glb` · seat | Selected bench assembly with a shared texture atlas |
| [Fire Hydrant](https://polyhaven.com/a/fire_hydrant) | `street_furniture.glb` · hydrant | Single hydrant with caps and chain |
| [Utility Box 01](https://polyhaven.com/a/utility_box_01) | `street_furniture.glb` · utility | Freestanding cabinet |
| [Water Manhole Cover](https://polyhaven.com/a/water_manhole_cover) | `street_furniture.glb` · cover | Flush-mounted frame and lid |

The four street meshes use simplified geometry, MikkTSpace tangents and WebP material maps. Their local origins are at ground level.

[Asphalt Damage Set 001](https://ambientcg.com/view?id=AsphaltDamageSet001) from ambientCG is available under [CC0 1.0](https://docs.ambientcg.com/license/). The four 1K atlas regions share `wear.webp` (colour and opacity) and `wear_nr.webp` (OpenGL normal XY and roughness).

## Near-field actors

The following [tevy assets](https://tevy.dev/models.json) are [CC0 1.0](https://creativecommons.org/publicdomain/zero/). The lightweight files in `actors/` use each model’s v1 LOD1 GLB. The three cars in `actors/detail/` use the same sources at v1 LOD0 with full interiors, body occlusion maps, tyre normals and the sedan’s paint texture. Both levels have fitted running lights, brake lights, indicators and reversing lights.

| Source | Local file | Preparation |
| --- | --- | --- |
| [Family Sedan](https://tevy.dev/models/family-sedan) | `family-sedan.glb` | Simplified cabin, paint, wheels, driver anchor and split lamp lenses |
| [Five-Door Hatchback](https://tevy.dev/models/hatchback) | `hatchback.glb` | Paint, wheels, driver anchor and split lamp lenses |
| [Mid-Size SUV](https://tevy.dev/models/suv) | `suv.glb` | Paint, wheels, driver anchor and split lamp lenses |
| [City Bicycle](https://tevy.dev/models/city-bicycle) | `city-bicycle.glb` | Riding configuration with saddle, crank and handlebar anchors |
| [Casual Walker](https://tevy.dev/models/casual-walker) | `casual-walker.glb` | Pedestrian and driver |
| [Dog Walker](https://tevy.dev/models/dog-walker) | `dog-walker.glb` | Pedestrian and driver |
| [Hiker](https://tevy.dev/models/hiker) | `hiker.glb` | Pedestrian |
| [Cyclist](https://tevy.dev/models/cyclist) | `cyclist.glb` | Rider |

The human rigs use normalized joint names, a garment tint mask, the original idle and walking motions, and a running variant derived from the walking cycle. The files use meshopt compression and WebP textures where applicable.

## Urban fleet

The following [tevy models](https://tevy.dev/models.json) are [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/). The browser versions use metre-scale body geometry, independent wheel pivots, a driver anchor, separate light channels, meshopt compression and WebP textures.

- [City bus](https://tevy.dev/models/city-bus), [garbage truck](https://tevy.dev/models/garbage-truck) and [cement mixer truck](https://tevy.dev/models/cement-mixer-truck)
- [Delivery van](https://tevy.dev/models/delivery-van), [pickup truck](https://tevy.dev/models/pickup-truck) and [ambulance](https://tevy.dev/models/ambulance)
- [City taxi](https://tevy.dev/models/city-taxi) and [estate car](https://tevy.dev/models/estate-car)

## Engine recordings

The loops in `engines/` are filtered, level-matched, crossfaded excerpts of the following [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) field recordings.

- AndrewAlexander, [car idle outside](https://freesound.org/people/AndrewAlexander/sounds/369054/) and [car idle inside](https://freesound.org/people/AndrewAlexander/sounds/369053/) for `petrol.wav` and `cabin.wav`
- microman502, [Elantra Engine Idle and Rev](https://freesound.org/people/microman502/sounds/865228/) for `compact.wav` and `drive.wav`
- qubodup, [Truck Engine Idle Loops](https://freesound.org/people/qubodup/sounds/187564/) for `truck.wav` and `diesel.wav`
