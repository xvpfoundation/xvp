import { copyFileSync, rmSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { defineConfig } from 'vite'

const path = (relative) => fileURLToPath(new URL(relative, import.meta.url))

export default defineConfig({
  root: path('.'),
  resolve: {
    alias: {
      'xvp-web/player': path('../../packages/xvp-web/src/ui/player.ts'),
      'xvp-web': path('../../packages/xvp-web/src/sdk.ts'),
    },
  },
  // The decoders, the licenses and the logo of the SDK.
  publicDir: '../../packages/xvp-web/public',
  // The unit tests run Vite too. With one cache for both, they would break a running page.
  cacheDir: path('../../node_modules/.vite/xvp-app'),
  // Everything in this folder has its digest in its name, so browsers keep it.
  build: { assetsDir: 'app' },
  plugins: [
    {
      name: 'for-cloudflare',
      apply: 'build',
      closeBundle() {
        rmSync(path('dist/night-signal.mp4'), { force: true })
        copyFileSync(path('headers.txt'), path('dist/_headers'))
      },
    },
  ],
})
