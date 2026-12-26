// The player at xvp.app: files only, without code of its own on the server.
export default {
  worker: {
    name: 'xvp-app',
    compatibilityDate: '2026-07-01',
    workersDev: false,
    previewUrls: false,
    domains: ['xvp.app'],
    assets: { notFoundHandling: 'none' },
  },
}
