import { resolve } from 'node:path';

const dist = resolve(process.env.MOVARA_REPOSITORY, '.local/docs-site/dist');
const base = new URL(process.env.VITEPRESS_BASE || '/Movara/', 'https://docs.invalid');
const anchors = new Map();
const links = [];
for await (const path of new Bun.Glob('**/*.html').scan(dist)) {
    const page = new URL(path, base);
    const ids = new Set();
    anchors.set(page.pathname, ids);
    const parser = new HTMLRewriter()
        .on('[id]', { element(el) { ids.add(el.getAttribute('id')); } })
        .on('a[href]', {
            element(el) {
                const target = new URL(el.getAttribute('href'), page);
                if (target.origin === base.origin && target.hash) links.push([page, target]);
            },
        });
    await parser.transform(new Response(Bun.file(resolve(dist, path)))).text();
}

const errors = [];
for (const [page, target] of links) {
    const id = decodeURIComponent(target.hash.slice(1));
    const path = target.pathname.replace(/\/$/, '/index.html');
    if (!anchors.get(path)?.has(id)) errors.push(`${page.pathname} -> ${path}#${id}`);
}
if (errors.length) throw new Error('Broken anchors:\n' + errors.join('\n'));
console.log(`Checked ${links.length} fragment links across ${anchors.size} pages.`);
