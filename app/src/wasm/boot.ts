import '@/store/theme'
import { downloadSize } from '@/lib/bytes'
import { bind, type Progress, type Startup } from './transport'
import './boot.css'

const saved = localStorage.getItem('movara.language')
const zh = saved === 'zh' || (!saved && navigator.language.startsWith('zh'))
const labels = zh
    ? {
          download: '下载仿真引擎',
          init: '启动仿真',
          map: '加载港湾大道',
          ready: '准备工作台',
      }
    : {
          download: 'Downloading simulation engine',
          init: 'Starting simulation',
          map: 'Loading Harbor Avenue',
          ready: 'Preparing workspace',
      }

export async function boot() {
    document.documentElement.lang = zh ? 'zh-CN' : 'en'
    const root = document.getElementById('root')!
    root.innerHTML = `<div id="startup">
        <section>
            <div class="wordmark"><img width="28" height="26" alt="" src="${import.meta.env.BASE_URL}movara.svg">Movara</div>
            <div class="phase"><span role="status"></span><small>1 / 3</small></div>
            <progress max="100"></progress>
            <div class="meta"><output></output><a href="../">${zh ? '返回文档' : 'Documentation'} ↗</a></div>
        </section>
    </div>`
    const status = root.querySelector('[role=status]')!
    const step = root.querySelector('.phase small')!
    const progress = root.querySelector('progress')!
    const detail = root.querySelector('output')!
    status.textContent = labels.download
    detail.textContent = downloadSize(0, Number(import.meta.env.VITE_WASM_SIZE))
    try {
        const engine = new Worker(new URL('./worker.ts', import.meta.url), { type: 'module' })
        bind(engine)
        const ready = new Promise<Startup>((resolve, reject) => {
            engine.onerror = (e) => reject(new Error(e.message))
            engine.onmessage = ({ data }: MessageEvent<Startup | Progress | { error: string }>) => {
                if ('error' in data) return reject(new Error(data.error))
                if ('project' in data) {
                    progress.value = 100
                    status.textContent = labels.ready
                    engine.onmessage = null
                    resolve(data)
                    return
                }
                const { stage, loaded, total } = data
                const fraction = total ? Math.min(1, loaded / total) : 0
                step.textContent = stage === 'map' ? '3 / 3' : stage === 'init' ? '2 / 3' : '1 / 3'
                status.textContent = labels[stage]
                if (stage !== 'download' || total)
                    progress.value = stage === 'map' ? 91 : stage === 'init' ? 80 : fraction * 74
                detail.textContent =
                    downloadSize(loaded, total) +
                    (stage === 'download' && total
                        ? '   ·   ' + Math.floor(fraction * 100) + '%'
                        : '')
            }
        })
        const [initial, app] = await Promise.all([ready, import('../main')])
        app.mount(initial)
    } catch (error) {
        status.textContent = zh ? '启动失败，请刷新重试' : 'Startup failed. Reload to retry.'
        console.error(error)
        detail.textContent = navigator.onLine
            ? ''
            : zh
              ? '请检查网络连接'
              : 'Check your connection.'
        progress.value = 0
    }
}
