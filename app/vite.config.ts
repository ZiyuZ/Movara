import { streetAssets } from './build/assets'
import { fileURLToPath, URL } from 'node:url'
import { defineConfig, loadEnv } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'

export default defineConfig(({ mode }) => {
    const { VITE_SERVER_URL } = loadEnv(mode, process.cwd())
    return {
        plugins: [react(), tailwindcss(), streetAssets()],
        optimizeDeps: {
            // Keep AllWeatherJS's module-worker URLs relative to its source.
            exclude: ['allweatherjs'],
            include: [
                'three',
                'three/webgpu',
                'three/tsl',
                '@react-three/fiber',
                'three/addons/tsl/display/BloomNode.js',
                'three/addons/libs/meshopt_decoder.module.js',
                'meshoptimizer/simplifier',
                'three/addons/tsl/display/GTAONode.js',
                'three/addons/tsl/display/SSRNode.js',
                'three/addons/csm/CSMShadowNode.js',
                'three/addons/lines/webgpu/Line2.js',
            ],
        },
        resolve: {
            alias: { '@': fileURLToPath(new URL('./src', import.meta.url)) },
            dedupe: ['react', 'react-dom', 'three'],
        },
        build: {
            rolldownOptions: {
                output: {
                    codeSplitting: {
                        groups: [
                            { name: 'three-core', test: /three\/build\/three\.core\.js/ },
                            { name: 'three-webgpu', test: /three\/build\/three\.webgpu\.js/ },
                            { name: 'three-webgl', test: /three\/build\/three\.module\.js/ },
                            { name: 'i18n', test: /node_modules\/(?:react-)?i18next\// },
                            { name: 'react-dom', test: /node_modules\/react-dom\// },
                        ],
                    },
                },
            },
        },
        server: {
            proxy: { '/api': { target: VITE_SERVER_URL || 'http://127.0.0.1:8765', ws: true } },
        },
    }
})
