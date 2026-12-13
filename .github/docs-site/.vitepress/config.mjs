import { defineConfig } from 'vitepress';
import { statSync } from 'node:fs';
import { posix, resolve } from 'node:path';

if (!process.env.MOVARA_REPOSITORY) {
    throw new Error('MOVARA_REPOSITORY must point to the repository root');
}
const workspace = resolve(process.env.MOVARA_REPOSITORY, '.local/docs-site');
const base = process.env.VITEPRESS_BASE || '/Movara/';

const link = (text, file) => ({ text, link: `/${file}.html` });
const platform = [
    {
        text: '平台与工程',
        items: [
            link('平台需求', 'docs/zh/requirements'),
            link('路线图', 'docs/zh/ROADMAP'),
            link('工程筹备计划', 'docs/zh/TODO'),
            link('开发指南', 'docs/zh/development'),
            link('同类工具对比', 'docs/zh/comparisons'),
        ],
    },
    {
        text: '原型与验证',
        items: [
            link('技术原型方案', 'docs/zh/core/prototype'),
            link('技术验证计划', 'docs/zh/core/validation'),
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
                    link('模型接入与任务', 'docs/zh/core/agents/policies'),
                    link('运动与接触', 'docs/zh/core/agents/motion'),
                    link('感知、制动与首次接触', 'docs/zh/core/agents/braking'),
                    link('轨迹编制与执行', 'docs/zh/core/agents/trajectory'),
                ],
            },
            link('执行与记录', 'docs/zh/core/execution'),
            link('行为模型', 'docs/zh/core/models'),
            link('交通模型对照', 'docs/zh/core/traffic_comparison'),
            link('SUMO 参考模型的设计取舍', 'docs/zh/core/sumo_behavior'),
            link('SUMO 原生轨迹验证', 'docs/zh/core/sumo'),
            link('环境与道路异常', 'docs/zh/core/environment'),
            link('冲突消解与安全护盾', 'docs/zh/core/conflict_resolution'),
            link('交通信号控制', 'docs/zh/core/signal_control'),
            link('通用场景事件系统', 'docs/zh/core/scenario_events'),
        ],
    },
];
const scene = [{
    text: '场景制作与编译',
    items: [
        link('设计与组件边界', 'docs/zh/scene/README'),
        link('工程编辑与 Agent 接口', 'docs/zh/scene/authoring'),
        link('命令行场景编辑', 'docs/zh/scene/cli'),
    ],
}];
const client = [{
    text: 'Godot 客户端',
    items: [
        link('设计入口', 'docs/zh/client/README'),
        link('客户端架构与双视角', 'docs/zh/client/architecture'),
        link('三维资产制作与导入', 'docs/zh/client/asset_pipeline'),
        link('程序化三维场景设计', 'docs/zh/client/procedural_scene'),
        link('植被生成与替换', 'docs/zh/client/vegetation'),
        link('工作区与交互', 'docs/zh/client/workspace'),
        link('内置道路编辑器设计', 'docs/zh/client/road_editor'),
        link('视觉与组件', 'docs/zh/client/visual-design'),
        link('设计参数', 'docs/zh/client/tokens'),
        link('组件与操作规则', 'docs/zh/client/components'),
        link('视口布局编辑与属性浮层', 'docs/zh/client/hud_layout_editor'),
        link('轨迹编辑交互', 'docs/zh/client/trajectory-editor'),
        link('工作区原型', 'docs/zh/client/prototype/README'),
    ],
}];
const python = [{
    text: 'Python API',
    items: [
        link('概览', 'docs/zh/python-api/README'),
        link('运行模型', 'docs/zh/python-api/runtime'),
        link('连接与会话', 'docs/zh/python-api/session'),
        link('数据与控制', 'docs/zh/python-api/data-and-control'),
        link('事件与回调', 'docs/zh/python-api/events'),
        link('本机通信', 'docs/zh/python-api/transport'),
        link('使用示例', 'docs/zh/python-api/examples'),
    ],
}];
const enDocs = [{
    text: 'English Documentation',
    items: [
        link('Overview', 'docs/en/README'),
    ],
}];

export default defineConfig({
    lang: 'zh-CN',
    title: 'Movara',
    description: '面向自主式交通系统多主体交互的交通仿真平台',
    base,
    head: [['link', { rel: 'icon', type: 'image/svg+xml', href: `${base}logo.svg` }]],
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
                    if (/^(client|crates|python|assets|scripts)\//.test(file)) {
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
            link('平台总览', 'docs/zh/requirements'),
            link('仿真核心', 'docs/zh/core/core'),
            link('场景制作与编译', 'docs/zh/scene/README'),
            link('Godot 客户端', 'docs/zh/client/README'),
            link('Python API', 'docs/zh/python-api/README'),
            link('English', 'docs/en/README'),
        ],
        sidebar: {
            '/docs/en/': enDocs,
            '/docs/zh/core/': core,
            '/docs/zh/scene/': scene,
            '/docs/zh/client/': client,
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
        editLink: {
            pattern: ({ relativePath }) => 'https://github.com/ZiyuZ/Movara/edit/main/'
                + (relativePath === 'index.md' ? '.github/docs-site/home.md' : relativePath),
            text: '在 GitHub 上编辑本页',
        },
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
