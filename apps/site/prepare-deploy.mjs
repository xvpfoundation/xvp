// Produce Cloudflare Build Output v1 for `cf deploy --prebuilt`. Only dist is public.
import { copyFileSync, cpSync, mkdirSync, rmSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

process.chdir(fileURLToPath(new URL('.', import.meta.url)))
const output = '.cloudflare/output/v1'
const worker = output + '/workers/default'
const modules = ['worker.js', '.cache/film-size.js', '.cache/server-error.js']
const config = {
  name: 'xvp-foundation',
  compatibilityDate: '2026-07-01',
  workersDev: false,
  previewUrls: false,
  domains: ['xvpfoundation.com'],
  env: { ASSETS: { type: 'assets' } },
  assets: {
    runWorkerFirst: ['/', '/*/', '/500', '/night-signal*'],
    htmlHandling: 'auto-trailing-slash',
    notFoundHandling: '404-page',
  },
  manifest: {
    type: 'complete',
    mainModule: modules[0],
    modules: Object.fromEntries(modules.map((file) => [file, { type: 'esm' }])),
  },
}

rmSync(output, { recursive: true, force: true })
mkdirSync(worker + '/bundle/.cache', { recursive: true })
for (const file of modules) copyFileSync(file, worker + '/bundle/' + file)
cpSync('dist', worker + '/assets', { recursive: true })
writeFileSync(worker + '/worker.config.json', JSON.stringify(config))
writeFileSync(output + '/config.json', JSON.stringify({ buildContext: { isPreview: false } }))
