import DefaultTheme from 'vitepress/theme';
import Layout from './Layout.vue';
import './style.css';
import './home.css';

function installImageLightbox() {
    if (typeof window === 'undefined' || window.__movaraLightboxInstalled) {
        return;
    }
    window.__movaraLightboxInstalled = true;

    let overlay = null;
    let stage = null;
    let content = null;
    let zoomLabel = null;
    let captionEl = null;
    let scale = 1;
    let tx = 0;
    let ty = 0;
    let dragging = false;
    let startX = 0;
    let startY = 0;

    function applyTransform() {
        if (!content) return;
        content.style.transform = `translate(${tx}px, ${ty}px) scale(${scale})`;
        if (zoomLabel) {
            zoomLabel.textContent = `${Math.round(scale * 100)}%`;
        }
    }

    function resetView() {
        scale = 1;
        tx = 0;
        ty = 0;
        applyTransform();
    }

    function setScale(next) {
        scale = Math.min(5, Math.max(0.5, next));
        applyTransform();
    }

    function ensureOverlay() {
        if (overlay) return;
        overlay = document.createElement('dialog');
        overlay.className = 'movara-lightbox';
        overlay.innerHTML = `
            <div class="movara-lightbox-toolbar">
                <button type="button" data-action="out">−</button>
                <span class="movara-lightbox-zoom">100%</span>
                <button type="button" data-action="in">+</button>
                <button type="button" data-action="reset">1:1</button>
                <button type="button" data-action="close" autofocus>&times;</button>
            </div>
            <div class="movara-lightbox-stage"></div>
            <div class="movara-lightbox-caption"></div>
        `;
        stage = overlay.querySelector('.movara-lightbox-stage');
        zoomLabel = overlay.querySelector('.movara-lightbox-zoom');
        captionEl = overlay.querySelector('.movara-lightbox-caption');

        overlay.addEventListener('click', (event) => {
            const btn = event.target.closest('button[data-action]');
            if (btn) {
                const action = btn.dataset.action;
                if (action === 'in') setScale(scale * 1.25);
                else if (action === 'out') setScale(scale / 1.25);
                else if (action === 'reset') resetView();
                else if (action === 'close') overlay.close();
                return;
            }
            if (event.target === overlay || event.target === stage) {
                overlay.close();
            }
        });

        overlay.addEventListener('wheel', (event) => {
            event.preventDefault();
            const factor = event.deltaY < 0 ? 1.15 : 1 / 1.15;
            setScale(scale * factor);
        }, { passive: false });

        stage.addEventListener('pointerdown', (event) => {
            if (!content || event.button !== 0) return;
            if (event.target !== content && !content.contains(event.target)) return;
            dragging = true;
            startX = event.clientX - tx;
            startY = event.clientY - ty;
            stage.setPointerCapture(event.pointerId);
            stage.classList.add('is-dragging');
        });

        stage.addEventListener('pointermove', (event) => {
            if (!dragging) return;
            tx = event.clientX - startX;
            ty = event.clientY - startY;
            applyTransform();
        });

        const stopDrag = () => {
            dragging = false;
            stage.classList.remove('is-dragging');
        };
        stage.addEventListener('pointerup', stopDrag);
        stage.addEventListener('pointercancel', stopDrag);
        stage.addEventListener('dblclick', resetView);

        overlay.addEventListener('keydown', (event) => {
            if (event.ctrlKey || event.metaKey) return;
            if (event.key === '+' || event.key === '=') setScale(scale * 1.25);
            else if (event.key === '-') setScale(scale / 1.25);
            else if (event.key === '0') resetView();
        });

        document.body.appendChild(overlay);
    }

    function openTarget(target) {
        ensureOverlay();
        const labels = document.documentElement.lang.startsWith('en')
            ? { preview: 'Image preview', out: 'Zoom out', in: 'Zoom in', reset: 'Reset zoom', close: 'Close' }
            : { preview: '图片预览', out: '缩小', in: '放大', reset: '还原', close: '关闭' };
        overlay.setAttribute('aria-label', labels.preview);
        for (const button of overlay.querySelectorAll('button[data-action]')) {
            button.title = labels[button.dataset.action];
            button.setAttribute('aria-label', button.title);
        }
        stage.innerHTML = '';
        if (target.tagName.toLowerCase() === 'img') {
            const img = document.createElement('img');
            img.src = target.currentSrc || target.src;
            img.alt = target.alt || '';
            img.className = 'movara-lightbox-content';
            img.draggable = false;
            content = img;
        } else {
            const cloned = target.cloneNode(true);
            cloned.classList.add('movara-lightbox-content');
            content = cloned;
        }
        let captionText = '';
        const fig = target.closest('figure');
        if (fig) {
            captionText = fig.querySelector('figcaption')?.textContent?.trim() || '';
        }
        if (!captionText && target.tagName.toLowerCase() === 'img') {
            captionText = target.alt?.trim() || '';
        }
        if (captionEl) {
            captionEl.textContent = captionText;
            captionEl.style.display = captionText ? 'block' : 'none';
        }
        stage.appendChild(content);
        resetView();
        overlay.showModal();
    }

    document.addEventListener('click', (event) => {
        const img = event.target.closest('.home-shot')?.querySelector('img:not([aria-hidden="true"])')
            || event.target.closest('.vp-doc img');
        if (img && !img.closest('a')) {
            openTarget(img);
            return;
        }
        const svg = event.target.closest('.vp-doc .mermaid svg');
        if (svg) {
            openTarget(svg);
        }
    });
}

export default {
    extends: DefaultTheme,
    Layout,
    enhanceApp() {
        installImageLightbox();
    },
};
