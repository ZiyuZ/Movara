import { cp, copyFile, mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { resolve, basename } from 'node:path';
if (!process.env.MOVARA_REPOSITORY) {
    throw new Error('MOVARA_REPOSITORY must point to the repository root');
}
const root = resolve(process.env.MOVARA_REPOSITORY);
const target = resolve(root, '.local/docs-site/project/content');
const sources = ['docs'];

// 保持仓库相对路径，使源文档中的跨模块链接与图片引用继续有效。
await rm(target, { recursive: true, force: true });
await mkdir(target, { recursive: true });
for (const source of sources) {
    await cp(resolve(root, source), resolve(target, source), {
        recursive: true,
        filter: (file) => !['archive', 'workbench', '.local', 'notes', 'diagrams', 'TODO.md'].includes(basename(file))
            && !basename(file).endsWith('-task-prompt.md'),
    });
}
const version = process.env.GITHUB_SHA?.slice(0, 10);
await mkdir(resolve(target, 'en'), { recursive: true });
for (const [file, page] of [['home.md', 'index.md'], ['home.en.md', 'en/index.md']]) {
    const home = await readFile(new URL(file, import.meta.url), 'utf8');
    await writeFile(resolve(target, page),
        version ? home.replace('link: /demo/', `link: /demo/?v=${version}`) : home);
}
await mkdir(resolve(target, 'public/scenes'), { recursive: true });
await copyFile(resolve(target, 'docs/assets/scenes/hasselt/preview.jpg'), resolve(target, 'public/scenes/hasselt.jpg'));
await copyFile(resolve(root, 'docs/assets/movara.svg'), resolve(target, 'public/logo.svg'));
await copyFile(resolve(root, 'LICENSE'), resolve(target, 'public/LICENSE.txt'));
console.log('Documentation sources prepared in .local/docs-site/project/content');
