import { fileURLToPath } from 'node:url'
import { defineConfig } from 'vite'

const sdk = (file) => fileURLToPath(new URL('../../packages/xvp-web/src/' + file, import.meta.url))

export default defineConfig({
  // The player uses the SDK as any other application does: by name, and nothing inside it.
  resolve: { alias: { 'xvp-web/player': sdk('ui/player.ts'), 'xvp-web': sdk('sdk.ts') } },
  publicDir: '../../packages/xvp-web/public',
  // The unit tests run Vite too. With one cache for both, they would break a running page.
  cacheDir: '../../node_modules/.vite/web',
  build: { outDir: '../../dist', emptyOutDir: true },
})
