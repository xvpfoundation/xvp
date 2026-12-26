// Bundle the SDK and its player, without the web application, sample or local lab.
import { build } from 'vite'
const out = 'dist-web'

// An app's bundler may turn a small file into a data address. A worker with such an
// address belongs to no site, so it cannot load its module.
const separateWorkers = {
  name: 'separate-workers',
  generateBundle(_, bundle) {
    const { code } = bundle['index.js']
    const workers = /(assets\/[\w-]*worker-[\w-]+\.js)/g
    if (!workers.test(code)) this.error('The SDK starts no workers')
    bundle['index.js'].code = code.replace(workers, '$1?no-inline')
  },
}

// The controls load the SDK beside them, and only when somebody wants to play.
const separateSdk = {
  name: 'separate-sdk',
  enforce: 'pre',
  resolveId: (id) => (id === '../sdk' ? { id: './index.js', external: true } : undefined),
  // They name the file of the SDK, and do not bring another one.
  transform: (code, id) =>
    id.endsWith('/ui/engine.ts') ? code.replace("'../../generated/", "'./assets/") : undefined,
}

const shared = { configFile: false, publicDir: false, base: './' }

await build({
  ...shared,
  plugins: [separateWorkers],
  worker: { rolldownOptions: { output: { assetFileNames: 'assets/[name][extname]' } } },
  build: {
    outDir: out,
    emptyOutDir: true,
    assetsInlineLimit: 0,
    rolldownOptions: {
      input: 'packages/xvp-web/src/sdk.ts',
      preserveEntrySignatures: 'strict',
      output: { entryFileNames: 'index.js', assetFileNames: 'assets/[name][extname]' },
    },
  },
})
await build({
  ...shared,
  plugins: [separateSdk],
  build: {
    outDir: out,
    emptyOutDir: false,
    // As a library, it gets no helper that preloads what a page needs.
    lib: {
      entry: 'packages/xvp-web/src/ui/player.ts',
      formats: ['es'],
      fileName: () => 'player.js',
    },
    rolldownOptions: { output: { minify: true } },
  },
})
