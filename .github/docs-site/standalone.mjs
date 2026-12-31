// The site and the downloadable file share Markdown, Vue components and media.
// Vite library mode embeds assets as data URLs. No private scene checkout is needed.
import vue from '@vitejs/plugin-vue';
import { build } from 'vite';
import { createMarkdownRenderer } from 'vitepress';
import { readFile, writeFile, mkdir, mkdtemp, rm } from 'node:fs/promises';
import { resolve } from 'node:path';
import { pages } from './.vitepress/languages.js';

const root = resolve('content');
const site = new URL(process.env.VITEPRESS_BASE || '/Movara/',
    process.env.MOVARA_SITE_URL || 'https://ziyuz.github.io');
const dir = await mkdtemp(resolve('.offline-'));

try {
    const md = await createMarkdownRenderer(root);
    for (const [lang, route] of Object.entries(pages.hasselt)) {
        const file = route.replace(/\.html$/, '.md');
        const env = { relativePath: file };
        const body = md.render(await readFile(resolve(root, file), 'utf8'), env);
        const script = env.sfcBlocks.scripts.map(s => s.content).join('\n');
        await writeFile(resolve(dir, lang + '.vue'), script + '\n<template>' + body + '</template>');
    }
    const entry = resolve(dir, 'main.js');
    await writeFile(entry, `
        import { createApp } from 'vue'
        import Offline from '@theme/scene/Offline.vue'
        createApp(Offline).mount('#app')
    `);
    const [{ output }] = await build({
        configFile: false,
        publicDir: false,
        plugins: [vue()],
        base: site.href,
        mode: 'standalone',
        logLevel: 'warn',
        resolve: { alias: { '@theme': resolve('.vitepress/theme'), '@offline': dir } },
        define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: false },
        build: {
            write: false,
            lib: { entry, name: 'HasseltPreview', formats: ['iife'] },
        },
    });
    const script = output.find(item => item.isEntry).code.replace(/<\/script/gi, '<\\/script');
    const css = output.find(item => item.fileName.endsWith('.css')).source;
    if (output.length !== 2 || !script.includes('data:video/mp4;base64,')) {
        throw new Error('Expected one script with embedded video and one stylesheet');
    }
    const notices = await Promise.all(['content/public/LICENSE.txt', 'node_modules/vue/LICENSE',
        'node_modules/@vueuse/core/LICENSE'].map(file => readFile(file, 'utf8')));
    const html = `<!doctype html>
<!-- Movara · Vue · VueUse\n${notices.join('\n').replaceAll('-->', '--&gt;')} -->
<html lang="en"><head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Hasselt · Dusartplein (Preview) | Movara</title>
<style>${css}</style>
</head><body>
<div id="app"></div>
<noscript>Enable JavaScript to view the scene. 请启用 JavaScript 查看场景。</noscript>
<script>${script}</script>
</body></html>\n`;
    const destination = resolve('../dist/scenes');
    await mkdir(destination, { recursive: true });
    await writeFile(resolve(destination, 'Hasselt.html'), html);
    console.log('Built bilingual scenes/Hasselt.html (' + (Buffer.byteLength(html) / 1048576).toFixed(1) + ' MiB)');
} finally {
    await rm(dir, { recursive: true, force: true });
}
