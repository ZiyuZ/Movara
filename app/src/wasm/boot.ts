import { currentLanguage } from '@/i18n/language'
import '@/lib/appearance'
import { downloadSize } from '@/lib/bytes'
import type { Progress } from './transport'
import { articleLink, linkedExample } from '@/lib/examples'
import './boot.css'
import './spotlight.css'
import './tour.css'

const zh = currentLanguage(true) === 'zh'
const entry = linkedExample(new URLSearchParams(location.search))
const back = articleLink(entry, zh ? 'zh' : 'en') ?? (zh ? '../' : '../en/')
const minWidth = 960
const labels = zh
    ? {
          download: '下载仿真引擎',
          init: '启动仿真',
          map: entry ? '加载 ' + entry.name : '加载港湾大道',
          ready: '准备工作台',
      }
    : {
          download: 'Downloading simulation engine',
          init: 'Starting simulation',
          map: entry ? 'Loading ' + entry.name : 'Loading Harbor Avenue',
          ready: 'Preparing workspace',
      }

export async function boot() {
    document.documentElement.lang = zh ? 'zh-CN' : 'en'
    const root = document.getElementById('root')!
    root.innerHTML = `<div id="startup">
        <section>
            <div class="wordmark"><img width="28" height="26" alt="" src="${import.meta.env.BASE_URL}movara.svg">Movara</div>
            <div class="width-notice" role="status">
                <h1>${zh ? '请使用更宽的窗口' : 'Use a wider window'}</h1>
                <p>${
                    zh
                        ? `请将浏览器窗口拉宽至 ${minWidth} 像素以上，或在电脑上打开。宽度足够时，演示会自动继续。`
                        : `Widen this window to at least ${minWidth} px or open the demo on a computer. It will continue automatically.`
                }</p>
            </div>
            <div class="phase"><span role="status"></span><small>1 / 3</small></div>
            <progress max="100"></progress>
            <div class="meta"><output></output><a href="${back}">${zh ? '返回文档' : 'Documentation'} ↗</a></div>
        </section>
    </div>`
    const startup = root.querySelector('#startup')!
    const status = root.querySelector('.phase span')!
    const step = root.querySelector('.phase small')!
    const progress = root.querySelector('progress')!
    const detail = root.querySelector('output')!
    // Gate both expensive boundaries. A resize during download keeps the bytes
    // already received and waits to start the tour until the editor fits.
    const viewport = matchMedia(`(min-width: ${minWidth}px)`)
    const resize = () => startup.toggleAttribute('data-narrow', !viewport.matches)
    const waitForSpace = () =>
        viewport.matches
            ? undefined
            : new Promise<void>((resolve) => {
                  viewport.addEventListener('change', () => resolve(), { once: true })
              })
    viewport.addEventListener('change', resize)
    resize()
    await waitForSpace()
    status.textContent = labels.download
    detail.textContent = downloadSize(0, Number(import.meta.env.VITE_WASM_SIZE))
    try {
        const engine = new Worker(new URL('./worker.ts', import.meta.url), { type: 'module' })
        const ready = new Promise<void>((resolve, reject) => {
            engine.onerror = (e) => reject(new Error(e.message))
            engine.onmessage = ({ data }: MessageEvent<{ ready: true } | Progress | { error: string }>) => {
                if ('error' in data) return reject(new Error(data.error))
                if ('ready' in data) {
                    engine.onmessage = null
                    resolve()
                    return
                }
                const { stage, loaded, total } = data
                const fraction = total ? Math.min(1, loaded / total) : 0
                step.textContent = stage === 'init' ? '2 / 3' : '1 / 3'
                status.textContent = labels[stage]
                if (stage !== 'download' || total)
                    progress.value = stage === 'init' ? 80 : fraction * 74
                detail.textContent =
                    downloadSize(loaded, total) +
                    (stage === 'download' && total
                        ? '   ·   ' + Math.floor(fraction * 100) + '%'
                        : '')
            }
        })
        const [, app] = await Promise.all([ready, import('../main')])
        status.textContent = labels.map
        step.textContent = '3 / 3'
        detail.textContent = ''
        const cache = await app.prepareDemo(engine, entry, (loaded, total) => {
            detail.textContent = total ? downloadSize(loaded, total) : ''
            progress.value = total ? 80 + Math.min(16, 16 * loaded / total) : 96
        })
        progress.value = 100
        status.textContent = labels.ready
        await waitForSpace()
        app.mount(cache)
    } catch (error) {
        status.textContent = zh ? '启动失败，请刷新重试' : 'Startup failed. Reload to retry.'
        console.error(error)
        detail.textContent = navigator.onLine
            ? ''
            : zh
              ? '请检查网络连接'
              : 'Check your connection.'
        progress.value = 0
    } finally {
        viewport.removeEventListener('change', resize)
        startup.removeAttribute('data-narrow')
    }
}
