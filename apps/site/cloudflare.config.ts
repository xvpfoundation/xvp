import { bindings, defineConfig } from 'cf/config'

export default defineConfig({
  worker: {
    name: 'xvp-foundation',
    entrypoint: './worker.js',
    compatibilityDate: '2026-07-01',
    workersDev: false,
    previewUrls: false,
    domains: ['xvpfoundation.com'],
    env: { ASSETS: bindings.assets() },
    assets: {
      runWorkerFirst: ['/', '/*/', '/500', '/people/*', '/night-signal*'],
      htmlHandling: 'auto-trailing-slash',
      notFoundHandling: '404-page',
    },
  },
})
