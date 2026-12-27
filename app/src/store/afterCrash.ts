// A presentation cue for the demo only. Never add actors to the simulation or recorder.
export type AfterCrash = { run: string; rear: number; front: number; start: number }
export let afterCrash: AfterCrash | undefined
export function setAfterCrash(cue?: AfterCrash) {
    afterCrash = cue
}

export let doorScene: string | undefined
export function setDoorScene(run?: string) {
    doorScene = run
}
