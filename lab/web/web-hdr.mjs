// Run each archive in a fresh browser. Two inputs use A-B-B-A order.
// Continue after a failed transfer or build, and return failure at the end.
import { createHash } from 'node:crypto'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs'
import { join } from 'node:path'
import { tmpdir } from 'node:os'
import { chromium, firefox, webkit } from './browsers.mjs'
import { serve } from '../shared/server.mjs'
import {
  checkDynamicHdr,
  checkOutputHints,
  checkNativeHdr,
  checkPausedHdr,
  checkPreviewHdr,
} from '../../packages/xvp-web/tests/test-video-output.mjs'

const [name, ...archives] = process.argv.slice(2)
const browser = new Map([
  ['chrome', chromium],
  ['firefox', firefox],
  ['webkit', webkit],
]).get(name)
if (!browser || ![1, 2].includes(archives.length))
  throw Error('Supply chrome, firefox or webkit followed by one or two local SDK tarball paths.')
const shell = `<!doctype html><meta charset="utf-8"><main style="width:480px;height:270px"></main>
<script type="module">
import * as sdk from '/bench/index.js'
const { createPlayer, queryVideoOutput, queryAudioOutput } = sdk
window.queryAudioOutput=queryAudioOutput
window.queryVideoOutput=queryVideoOutput
window.player=await createPlayer(document.querySelector('main'))
window.player.volume = 0
</script>`
async function trial(archive) {
  const root = mkdtempSync(join(tmpdir(), 'xvp-hdr-'))
  let server, app
  try {
    const hash = createHash('sha256').update(readFileSync(archive)).digest('hex')
    execFileSync('tar', ['-xzf', archive, '-C', root, 'package/index.js', 'package/assets'])
    const files = [
      'index.js',
      ...readdirSync(join(root, 'package/assets')).map((n) => 'assets/' + n),
    ]
    const local = await serve(0, {
      mediaOnly: true,
      extraFiles: files.map((n) => ['/bench/' + n, join(root, 'package', n)]),
      installed(_, res) {
        res.writeHead(200, { 'Content-Type': 'text/html' }).end(shell)
      },
    })
    server = local.server
    app = await browser.launch(name === 'chrome' ? { channel: 'chrome' } : {})
    console.log(name, app.version(), hash)
    for (const check of [
      checkPreviewHdr,
      checkPausedHdr,
      checkOutputHints,
      checkNativeHdr,
      checkDynamicHdr,
    ]) {
      const page = await app.newPage()
      try {
        await page.goto(local.base + '/installed')
        await page.waitForFunction(() => !!window.player, null, { timeout: 5000 })
        await check(page)
      } catch (error) {
        process.exitCode = 1
        console.error(check.name, error)
      } finally {
        await page.close()
      }
    }
  } finally {
    await app?.close()
    server?.closeAllConnections()
    server?.close()
    rmSync(root, { recursive: true, force: true })
  }
}
for (const archive of archives.length === 2 ? [...archives, ...archives.toReversed()] : archives)
  await trial(archive)
