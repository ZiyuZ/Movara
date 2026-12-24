import { mkdirSync, readdirSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { renderDiagram, type DiagramSpec, type Lang } from './lib/index.ts';

const repoRoot = resolve(import.meta.dir, '../..');
const specsDir = resolve(import.meta.dir, 'specs');

function collectSpecs(dir: string): string[] {
    const result: string[] = [];
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
        const full = join(dir, entry.name);
        if (entry.isDirectory()) {
            result.push(...collectSpecs(full));
        } else if (entry.isFile() && entry.name.endsWith('.ts')) {
            result.push(full);
        }
    }
    return result.sort();
}

const args = process.argv.slice(2);
const langIdx = args.indexOf('--lang');
const langArg = langIdx >= 0 ? args[langIdx + 1] : 'zh';
const langs: Lang[] = langArg === 'all' ? ['zh', 'en'] : [langArg as Lang];

const outputs = new Set<string>();
const files = collectSpecs(specsDir);
let totalFiles = 0;
let totalOverflows = 0;

for (const file of files) {
    const mod = await import(file);
    const spec = mod.default as DiagramSpec;
    for (const lang of langs) {
        const outRel = spec.out[lang];
        if (!outRel) continue;
        const { svg, overflows } = renderDiagram(spec, lang);
        const outPath = resolve(repoRoot, outRel);
        const root = resolve(repoRoot, 'docs', lang, 'figures');
        if (!outPath.startsWith(root + '/') || !outPath.endsWith('.svg') || outputs.has(outPath)) {
            throw new Error(`Invalid or duplicate diagram output: ${outRel}`);
        }
        outputs.add(outPath);
        mkdirSync(dirname(outPath), { recursive: true });
        writeFileSync(outPath, svg, 'utf8');
        totalFiles++;
        if (overflows.length > 0) {
            totalOverflows += overflows.length;
            console.warn(`[WARN] ${outRel}:`);
            for (const msg of overflows) console.warn(`  - ${msg}`);
        } else {
            console.log(`[OK] ${outRel}`);
        }
    }
}

console.log(`Rendered ${totalFiles} SVG diagram(s), ${totalOverflows} overflow warning(s).`);
if (totalOverflows > 0) {
    process.exit(1);
}
