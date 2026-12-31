import { dusartplein, type ExampleTour } from './exampleTour'

// Only the built-in catalogue can specify a downloadable project. The URL
// query selects a key, never a fetch URL, file name or server path.
export type Example = {
    file: string
    name: string
    subtitle: string
    archive?: URL
    article?: string
    tour?: ExampleTour
}
export const harborAvenue: Example = {
    file: 'HarborAvenue',
    name: 'Harbor Avenue',
    subtitle: 'Urban grid',
}

// JSON samples live in the demo's maps directory and use the worker loader.
// Packaged scenes use the same file importer as a local project.
export const mapExamples: Example[] = [
    harborAvenue,
    { file: 'RoadLab', name: 'Road Lab', subtitle: 'Lane transitions' },
    { file: 'ConflictLab', name: 'Conflict Lab', subtitle: 'Safety experiments' },
    { file: 'XinjiekouSquare', name: 'Xinjiekou Square', subtitle: 'Nanjing night drive' },
]
export const samples: Example[] = [
    ...mapExamples,
    {
        file: 'Hasselt',
        name: 'Hasselt · Dusartplein (Preview)',
        subtitle: 'Hasselt bus station',
        archive: new URL('../../../assets/maps/Hasselt.movara.zip', import.meta.url),
        article: 'hasselt',
        tour: dusartplein,
    },
]

export function samplePath(example: Example) {
    return 'assets/maps/' + example.file + '.movara.' + (example.archive ? 'zip' : 'json')
}

export function articleLink(example: Example | undefined, lang: 'en' | 'zh') {
    if (example?.article) return `../docs/${lang}/scenes/${example.article}.html?lang=${lang}`
}

export function linkedExample(params: URLSearchParams) {
    const names = params.getAll('sample')
    if (names.length !== 1) return
    return samples.find(sample => sample.file === names[0])
}
