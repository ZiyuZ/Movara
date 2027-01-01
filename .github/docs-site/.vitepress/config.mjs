import { languageScript, pages, pairFor } from './languages.js';
import { defineConfig } from 'vitepress';
import { readdirSync, statSync } from 'node:fs';
import { posix, resolve } from 'node:path';

if (!process.env.MOVARA_REPOSITORY) {
    throw new Error('MOVARA_REPOSITORY must point to the repository root');
}
const workspace = resolve(process.env.MOVARA_REPOSITORY, '.local/docs-site');
const base = process.env.VITEPRESS_BASE || '/Movara/';

const publicSite = new URL(base, process.env.MOVARA_SITE_URL || 'https://ziyuz.github.io');
const link = (text, file) => ({ text, link: `/${file}.html` });
const guide = [
    link('开始使用', 'docs/zh/workbench'),
    link('道路编辑', 'docs/zh/roads'),
    link('交通与信号', 'docs/zh/traffic'),
    link('实验与回放', 'docs/zh/experiments'),
];
const development = [
    link('本地运行与开发', 'docs/zh/development'),
    link('命令行', 'docs/zh/cli'),
    link('平台与服务接口', 'docs/zh/platform'),
    link('前端与渲染', 'docs/zh/frontend'),
];
const platform = [
    { text: '使用指南', items: guide },
    { text: '场景预览', items: [link('Hasselt · Dusartplein', 'docs/zh/scenes/hasselt')] },
    { text: '开发参考', collapsed: true, items: development },
    {
        text: '项目资料',
        collapsed: true,
        items: [
            link('平台需求', 'docs/zh/requirements'),
            link('同类工具对比', 'docs/zh/comparisons'),
            link('路线图', 'docs/zh/ROADMAP'),
        ],
    },
];
const core = [
    {
        text: '核心架构与模型',
        items: [
            link('核心设计', 'docs/zh/core/core'),
            link('路网与空间', 'docs/zh/core/network'),
            {
                text: '主体与运动',
                collapsed: false,
                items: [
                    link('主体总览', 'docs/zh/core/agents/README'),
                    link('状态与道路关系', 'docs/zh/core/agents/state'),
                    link('行为与控制', 'docs/zh/core/agents/behavior'),
                    link('第二代参与者决策架构', 'docs/zh/core/agents/decision'),
                    link('独立内核实施与验收', 'docs/zh/core/agents/decision-implementation'),
                    link('原生决策审计与实验基线', 'docs/zh/core/agents/decision-audit'),
                    link('驾驶员如何判断谁先汇入', 'docs/zh/core/agents/decision-theory'),
                    link('主观世界与持续记忆', 'docs/zh/core/agents/decision-memory'),
                    link('参与者何时改变行动', 'docs/zh/core/agents/decision-revision'),
                    link('赶时间的参与者还会停下来吗', 'docs/zh/core/agents/decision-motivation'),
                    link('主动观察与纵横向联合行动', 'docs/zh/core/agents/decision-vision'),
                    link('参与者会想到哪些行动', 'docs/zh/core/agents/decision-options'),
                    link('一次行动从观察到执行', 'docs/zh/core/agents/decision-lifecycle'),
                    link('双向反馈出现后，行为有多自然', 'docs/zh/core/agents/decision-reciprocal'),
                    link('怎样判断一次互动是否自然', 'docs/zh/core/agents/decision-naturalness'),
                    link('行动目的、对方的意图与纠正机会', 'docs/zh/core/agents/decision-intention'),
                    link('等待新线索时，还能怎样纠正', 'docs/zh/core/agents/decision-recovery'),
                    link('模型接入与任务', 'docs/zh/core/agents/policies'),
                    link('运动与接触', 'docs/zh/core/agents/motion'),
                    link('感知、制动与首次接触', 'docs/zh/core/agents/braking'),
                    link('轨迹编制与执行', 'docs/zh/core/agents/trajectory'),
                ],
            },
            link('执行与记录', 'docs/zh/core/execution'),
            link('行为模型', 'docs/zh/core/models'),
            link('交通模型对照', 'docs/zh/core/traffic_comparison'),
            link('CARLA TM', 'docs/zh/core/carla_tm'),
            link('行人交通', 'docs/zh/core/pedestrians'),
            link('交通路由', 'docs/zh/core/traffic-routing'),
            link('SUMO 参考模型的设计取舍', 'docs/zh/core/sumo_behavior'),
            link('SUMO 原生轨迹验证', 'docs/zh/core/sumo'),
            link('环境与道路异常', 'docs/zh/core/environment'),
            link('冲突消解与安全护盾', 'docs/zh/core/conflict_resolution'),
            link('交通信号控制', 'docs/zh/core/signal_control'),
            link('通用场景事件系统', 'docs/zh/core/scenario_events'),
        ],
    },
    {
        text: '原型与验证',
        items: [
            link('最小可复现实验', 'docs/zh/core/prototype'),
            link('技术验证计划', 'docs/zh/core/validation'),
        ],
    },
];
const scene = [{
    text: '场景制作与编译',
    items: [
        link('设计与组件边界', 'docs/zh/scene/README'),
        link('道路模型', 'docs/zh/scene/road-model'),
        link('工程编辑与 Agent 接口', 'docs/zh/scene/authoring'),
    ],
}];
const python = [{
    text: 'Python API 规划',
    items: [
        link('规划概览', 'docs/zh/python-api/README'),
    ],
}];
const enDocs = [{
    text: 'English Documentation',
    items: [
        link('Getting started', 'docs/en/README'),
    ],
}, {
    text: 'Scene previews',
    items: [link('Hasselt · Dusartplein', 'docs/en/scenes/hasselt')],
}];

const editLink = ({ relativePath }) => {
    const source = {
        'index.md': '.github/docs-site/home.md',
        'en/index.md': '.github/docs-site/home.en.md',
    }[relativePath] || relativePath;
    return 'https://github.com/ZiyuZ/Movara/edit/main/' + source;
};

const config = defineConfig({
    lang: 'zh-CN',
    title: 'Movara',
    description: '道路交通仿真与驾驶实验',
    locales: {
        en: {
            lang: 'en',
            label: 'English',
            description: 'Traffic simulation and driving experiments',
            themeConfig: {
                nav: [
                    link('User guide', 'docs/en/README'),
                    link('Hasselt preview', 'docs/en/scenes/hasselt'),
                ],
                outline: { level: [2, 3], label: 'On this page' },
                docFooter: { prev: 'Previous page', next: 'Next page' },
                sidebarMenuLabel: 'Menu',
                returnToTopLabel: 'Return to top',
                darkModeSwitchLabel: 'Appearance',
                lightModeSwitchTitle: 'Switch to light theme',
                darkModeSwitchTitle: 'Switch to dark theme',
                editLink: { pattern: editLink, text: 'Edit this page on GitHub' },
            },
        },
    },
    base,
    head: [['link', { rel: 'icon', type: 'image/svg+xml', href: `${base}logo.svg` }]],
    transformHead({ pageData }) {
        const pair = pairFor(pageData.relativePath);
        if (!pair) return [];
        const tags = languageScript(base, pair);
        for (const [key, path] of Object.entries(pair)) {
            tags.push(['link', { rel: 'alternate', hreflang: key, href: new URL(path, publicSite).href }]);
        }
        if (pair === pages.hasselt) {
            const language = pageData.relativePath.startsWith('docs/en/') ? 'en' : 'zh';
            const meta = {
                'og:type': 'article',
                'og:site_name': 'Movara',
                'og:title': pageData.title,
                'og:description': pageData.description,
                'og:url': new URL(pair[language], publicSite).href,
                'og:image': new URL('scenes/hasselt.jpg', publicSite).href,
            };
            for (const [property, content] of Object.entries(meta)) {
                tags.push(['meta', { property, content }]);
            }
            tags.push(['meta', { name: 'twitter:card', content: 'summary_large_image' }]);
        }
        return tags;
    },
    srcDir: resolve(workspace, 'project/content'),
    outDir: resolve(workspace, 'dist'),
    cacheDir: resolve(workspace, 'cache'),
    cleanUrls: false,
    markdown: {
        config(md) {
            // 仓库内的相对源码链接在文档站上指向同一版本的 GitHub 文件。
            const renderLink = md.renderer.rules.link_open;
            md.renderer.rules.link_open = (tokens, idx, options, env, self) => {
                const token = tokens[idx];
                const href = token.attrGet('href');
                if (href?.startsWith('../') && env.relativePath) {
                    const dir = posix.dirname(env.relativePath.replaceAll('\\', '/'));
                    const [path] = href.split(/[?#]/, 1);
                    const file = posix.join(dir, path);
                    if (/^(crates|python|assets|scripts|app)\//.test(file)) {
                        const source = resolve(process.env.MOVARA_REPOSITORY, file);
                        if (!statSync(source, { throwIfNoEntry: false })?.isFile()) {
                            throw new Error(`Missing source file ${file} in ${env.relativePath}`);
                        }
                        const ref = process.env.GITHUB_SHA || 'main';
                        token.attrSet('href', `https://github.com/ZiyuZ/Movara/blob/${ref}/${file}${href.slice(path.length)}`);
                    }
                }
                return renderLink(tokens, idx, options, env, self);
            };
            const defaultImage = md.renderer.rules.image
                || ((tokens, idx, options, _env, self) => self.renderToken(tokens, idx, options));
            md.renderer.rules.image = (tokens, idx, options, env, self) => {
                const token = tokens[idx];
                const alt = token.content?.trim();
                const html = defaultImage(tokens, idx, options, env, self);
                if (!alt || tokens.length !== 1) {
                    return html;
                }
                return `<figure class="movara-figure">${html}<figcaption>${md.utils.escapeHtml(alt)}</figcaption></figure>`;
            };
        },
    },
    themeConfig: {
        logo: '/logo.svg',
        nav: [
            { text: '使用指南', items: guide },
            { text: '参考资料', items: [
                link('仿真模型', 'docs/zh/core/core'),
                link('场景与道路规则', 'docs/zh/scene/README'),
                ...development,
            ] },
            link('Hasselt 预览版', 'docs/zh/scenes/hasselt'),
        ],
        sidebar: {
            '/docs/en/': enDocs,
            '/docs/zh/core/': core,
            '/docs/zh/scene/': scene,
            '/docs/zh/python-api/': python,
            '/docs/zh/': platform,
        },
        outline: { level: [2, 3], label: '本页内容' },
        docFooter: { prev: '上一页', next: '下一页' },
        sidebarMenuLabel: '文档目录',
        returnToTopLabel: '返回顶部',
        darkModeSwitchLabel: '外观',
        lightModeSwitchTitle: '切换到浅色主题',
        darkModeSwitchTitle: '切换到深色主题',
        socialLinks: [{ icon: 'github', link: 'https://github.com/ZiyuZ/Movara' }],
        editLink: { pattern: editLink, text: '在 GitHub 上编辑本页' },
        search: {
            provider: 'local',
            options: {
                miniSearch: {
                    options: {
                        // 同一分词函数用于构建索引与浏览器查询，无需外部搜索服务。
                        tokenize(text) {
                            const segmenter = new Intl.Segmenter('zh-CN', { granularity: 'word' });
                            return Array.from(segmenter.segment(text))
                                .filter((part) => part.isWordLike)
                                .map((part) => part.segment);
                        },
                    },
                },
                locales: {
                    root: {
                        translations: {
                            button: { buttonText: '搜索文档', buttonAriaLabel: '搜索文档' },
                            modal: {
                                displayDetails: '显示详细结果',
                                resetButtonTitle: '清空搜索',
                                backButtonTitle: '关闭搜索',
                                noResultsText: '没有找到相关文档',
                                footer: { selectText: '选择', navigateText: '导航', closeText: '关闭' },
                            },
                        },
                    },
                },
            },
        },
    },
});

// Check the published pages against the sidebar that VitePress selects for each URL.
const sidebar = config.themeConfig.sidebar;
const prefixes = Object.keys(sidebar).sort((a, b) => b.length - a.length);
function links(items) {
    return items.flatMap(item => item.items ? links(item.items) : [item.link]);
}
const targets = new Set();
for (const [prefix, items] of Object.entries(sidebar)) {
    for (const target of links(items)) {
        if (prefixes.find(p => target.startsWith(p)) !== prefix || targets.has(target)) {
            throw new Error(`Misplaced or duplicate sidebar link: ${target}`);
        }
        targets.add(target);
    }
}
for (const path of readdirSync(resolve(config.srcDir, 'docs'), { recursive: true })) {
    if (!path.endsWith('.md')) continue;
    const url = '/docs/' + path.replaceAll('\\', '/').replace(/\.md$/, '.html');
    if (!targets.delete(url)) throw new Error(`Missing sidebar link: ${url}`);
}
if (targets.size) throw new Error(`Missing sidebar pages: ${[...targets].join(', ')}`);

export default config;
