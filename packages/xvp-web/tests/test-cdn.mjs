// Play files that need a worker while the package comes from another origin.
import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import assert from 'node:assert/strict'

const types = { js: 'text/javascript', mjs: 'text/javascript', wasm: 'application/wasm' }

export function cdnSuite(site, cdn, root, dir) {
  const sdk = join(root, 'node_modules', 'xvp-web')
  const assets = readdirSync(join(sdk, 'assets')).map((name) => 'assets/' + name)
  for (const name of ['index.js', 'player.js', ...assets])
    cdn.routes.set('/xvp/' + name, (_, res) => {
      res.setHeader('Content-Type', types[name.split('.').pop()])
      res.end(readFileSync(join(sdk, name)))
    })
  // The policy that docs/hosting.md names for this.
  const policy = [
    "default-src 'none'",
    `script-src ${cdn.url} 'wasm-unsafe-eval'`,
    `worker-src blob: ${cdn.url}`,
    `connect-src 'self' ${cdn.url}`,
    'media-src blob:',
    "img-src 'self' blob: data:",
  ].join('; ')
  site.routes.set('/cdn.html', (_, res) => {
    res.setHeader('Content-Type', 'text/html')
    res.setHeader('Content-Security-Policy', policy)
    res.end(`<link rel="icon" href="data:,"><xvp-player></xvp-player>
      <script type="module" src="${cdn.url}/xvp/player.js"></script>`)
  })
  const films = {
    'disc.mpg': readFileSync('testdata/Disc.mpg'),
    'own.avi': readFileSync(join(dir, 'avi-mpeg4-ac3.avi')),
  }
  for (const [name, bytes] of Object.entries(films))
    site.routes.set('/cdn/' + name, (_, res) => res.end(bytes))

  return async function checkCdn(full) {
    const page = await full.context().browser().newPage()
    try {
      page.setDefaultTimeout(10000)
      await page.goto(site.url + '/cdn.html')
      const decoders = {}
      for (const name of Object.keys(films)) {
        await page.evaluate(async (file) => {
          window.player ??= await document.querySelector('xvp-player').ready
          const response = await fetch('/cdn/' + file)
          await window.player.open(new File([await response.blob()], file))
          await window.player.play()
        }, name)
        await page.waitForFunction(() => window.player.playback.currentTime > 0.3)
        decoders[name] = await page.evaluate(() => window.player.playback.decoder)
      }
      assert.deepEqual(decoders, {
        'disc.mpg': 'FFmpeg · WASM',
        'own.avi': 'XVP video + XVP audio',
      })
      console.log('Passed files that need a worker with the package on another origin')
    } finally {
      await page.close()
    }
  }
}
