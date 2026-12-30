# CARLA models and motion

The [CARLA Team](https://carla.org/) provides the Gen2 pedestrian meshes, skeletons and materials under [Creative Commons Attribution (CC BY)](https://github.com/carla-simulator/carla#licenses). The CARLA license notice does not specify a version. See the [Creative Commons attribution guide](https://creativecommons.org/share-your-work/cclicenses/).

Movara adapted four adult characters from the CARLA UE5 pedestrian collection for browser rendering. Each file contains a reduced mesh, a repacked colour, normal and material atlas set, WebP textures, meshopt compression and new animation tracks.

| CARLA pedestrian | Movara asset |
| --- | --- |
| SK_AsiaF01_G2 | `asiaf01_g2.glb` |
| SK_AsiaM01_A_G2 | `asiam01_g2.glb` |
| SK_AfroF01_A_G2 | `afrof01_g2.glb` |
| SK_AfroM01_A_G2 | `afrom01_g2.glb` |

The idle, walk, jog, stand-up, talking and listening motions come from the [Universal Animation Library by Quaternius](https://quaternius.com/packs/universalanimationlibrary.html) via [KinemIQ’s GLB collection](https://github.com/Kinemiq/free-game-animations/releases/tag/v1.0), under [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/). Movara retargeted the motion to the Gen2 skeleton, adjusted poses and aligned locomotion cycles.

## Passenger cars

The [CARLA Team](https://carla.org/) also provides the optional passenger cars under [CC BY](https://github.com/carla-simulator/carla#licenses). Movara repacked geometry with meshopt, resized and converted the textures to WebP and retained the wheel rig. The distant variants in `assets/vehicles/silhouettes.glb` use simplified geometry and baked vertex colours from the same four models. Brand names identify the vehicle models.

| CARLA vehicle | Movara asset |
| --- | --- |
| SK_BMWGranTourer | `bmwgrantourer.glb` |
| SK_ToyotaPrius | `toyotaprius.glb` |
| SK_AudiA2 | `audia2.glb` |
| SK_CitroenC3 | `citroenc3.glb` |
