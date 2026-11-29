import { mkdirSync, readdirSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { renderDiagram, type DiagramSpec, type Lang } from './lib/index.ts';

const repoRoot = resolve(import.meta.dir, '../..');
const specsDir = resolve(import.meta.dir, 'specs');

const args = process.argv.slice(2);
const langIdx = args.indexOf('--lang');
const langArg = langIdx >= 0 ? args[langIdx + 1] : 'zh';
const langs: Lang[] = langArg === 'all' ? ['zh', 'en'] : [langArg as Lang];

const files = readdirSync(specsDir).filter((f) => f.endsWith('.ts')).sort();
let totalFiles = 0;
let totalOverflows = 0;

for (const file of files) {
    const mod = await import(join(specsDir, file));
    const spec = mod.default as DiagramSpec;
    for (const lang of langs) {
        const outRel = spec.out[lang];
        if (!outRel) continue;
        const { svg, overflows } = renderDiagram(spec, lang);
        const outPath = resolve(repoRoot, outRel);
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
