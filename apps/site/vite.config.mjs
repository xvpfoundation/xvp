// `cf` builds and serves the Worker with this. `build.mjs` makes the pages in dist.
import { cloudflare } from '@cloudflare/vite-plugin'
import { defineConfig } from 'vite'

export default defineConfig({
  publicDir: 'dist',
  plugins: [cloudflare()],
})
