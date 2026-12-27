// AllWeatherJS 0.3 ships JavaScript. Only the interfaces used by the street view are needed.
declare module 'allweatherjs' {
    import type { Matrix3, Texture, Mesh, PerspectiveCamera, Scene } from 'three'
    import type { WebGPURenderer } from 'three/webgpu'
    type Quality = 'low' | 'medium' | 'high'
    type Direction = { x: number; y: number; z: number }
    type State = {
        sun: Direction
        moon: Direction
        time: number
        wetness: number
        season: number
    }
    export function createWeather(options: {
        day: number
        latitude: number
        direction: number
        cloudscape: { cirrus: number; ripples: number; development: number; spacing: number }
        timeScale: number
        transition: number
        flashes: boolean
        seed: number
    }): {
        set(controls: {
            clouds: number
            fog: number
            rain: number
            snow: number
            speed: number
        }): void
        setHour(hour: number): void
        update(seconds: number): State
    }
    type SkyFields = { daylight: Uint8Array; noise: Uint8Array }
    export function prepareSky(): Promise<SkyFields>
    export function createWeatherSky(options: {
        fields: SkyFields
        scene: Scene
        renderer: WebGPURenderer
        camera: PerspectiveCamera
    }): Promise<{
        sky: Mesh
        reflection: { skyTexture: { value: Texture }; toSky: { value: Matrix3 } }
        shadowUniforms: object
        update(state: State, quality: Quality): void
        invalidateHistory(): void
        dispose(): void
    }>
    export function createPrecipitation(options: {
        scene: Scene
        groundAt: (x: number, z: number) => number
        quality: Quality
        seed: number
    }): {
        group: import('three').Group
        update(camera: PerspectiveCamera, state: State, dt: number): void
        dispose(): void
    }
}

declare module 'allweatherjs/shadow-gpu' {
    import type { Node } from 'three/webgpu'
    export function createCloudShadow(inputs: object): () => Node<'float'>
}
