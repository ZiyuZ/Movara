// Preserve u64 seeds and identifiers until Rust decodes the project.
export const projectBody = (text: string) => '{"project":' + text + '}'

export async function fileBody(file: File) {
    const name = file.name.toLowerCase()
    if (name.endsWith('.movara.json')) return projectBody(await file.text())
    if (name.endsWith('.xodr')) return JSON.stringify({ xodr: await file.text() })
    throw new Error('Choose a .movara.json or .xodr file')
}
