// Alternate the shipped local MP4 route with a bare video element.
// Never report the element control as an SDK result.
import { createHash } from 'node:crypto'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs'
import { join } from 'node:path'
import { tmpdir } from 'node:os'
import { chromium, firefox, webkit } from './browsers.mjs'
import { serve } from '../shared/server.mjs'
import { check8k } from '../../packages/xvp-web/tests/test-8k.mjs'

const [browserName, path] = process.argv.slice(2)
const browser = new Map([
  ['chrome', chromium],
  ['firefox', firefox],
  ['webkit', webkit],
]).get(browserName)
if (!browser || !path || !process.env.XVP_PACK_DIR)
  throw Error(
    'Set XVP_PACK_DIR and supply chrome, firefox or webkit followed by the 8K fixture path.',
  )
const { version } = JSON.parse(readFileSync('packages/xvp-web/package.json', 'utf8'))
const archive = join(process.env.XVP_PACK_DIR, 'xvp-web-' + version + '.tgz')
const hash = (file) => createHash('sha256').update(readFileSync(file)).digest('hex')
console.log(
  '8K',
  browserName,
  process.env.XVP_8K_PROBE ?? 'crop',
  'archive',
  hash(archive),
  'fixture',
  hash(path),
)
const root = mkdtempSync(join(tmpdir(), 'xvp-8k-'))
const shell =
  '<!doctype html><meta charset="utf-8"><main style="position:relative;width:480px;height:270px"></main><button id="play">Play</button>'
const element = `
  const v=document.createElement('video')
  v.style.cssText='width:100%;height:100%'
  v.playsInline=true
  v.muted=true
  v.preload='auto'
  document.querySelector('main').append(v)
  window.player={
    open(file) {
      return new Promise((resolve,reject)=>{
        v.onloadeddata=resolve
        v.onerror=()=>reject(Error('Element failed'))
        v.src=URL.createObjectURL(file)
      })
    },
    get playback() {
      return {decoder:'Browser file',state:v.ended?'ended':v.paused?'paused':'playing',currentTime:v.currentTime}
    },
    play(){return v.play()},
    seek(t){v.currentTime=t},
    shutdown(){
      URL.revokeObjectURL(v.src)
      v.removeAttribute('src')
      v.load()
      v.remove()
    }
  }`
const sdk = `import {createPlayer} from '/bench/index.js'
  window.player=await createPlayer(document.querySelector('main'))
  window.player.volume = 0`
try {
  execFileSync('tar', ['-xzf', archive, '-C', root, 'package/index.js', 'package/assets'])
  const files = ['index.js', ...readdirSync(join(root, 'package/assets')).map((n) => 'assets/' + n)]
  const { base, server } = await serve(0, {
    mediaOnly: true,
    extraFiles: files.map((name) => ['/bench/' + name, join(root, 'package', name)]),
    installed(req, res) {
      const plain = req.headers['x-xvp-control'] === 'element'
      res
        .writeHead(200, { 'Content-Type': 'text/html' })
        .end(
          shell +
            '<script type="module">' +
            (plain ? element : sdk) +
            '\ndocument.querySelector("button").onclick=()=>window.player.play()</script>',
        )
    },
  })
  try {
    for (const plain of [false, true, true, false]) {
      const instance = await browser.launch(browserName === 'chrome' ? { channel: 'chrome' } : {})
      try {
        console.log(plain ? 'element' : 'sdk', instance.version())
        const page = await instance.newPage()
        const errors = []
        page.on('pageerror', (error) => errors.push(error.message))
        if (plain) await page.setExtraHTTPHeaders({ 'X-XVP-Control': 'element' })
        await page.goto(base + '/installed')
        await page.waitForFunction(() => window.player, null, { timeout: 5000 })
        await check8k(page, path, plain)
        if (errors.length) throw Error(errors.join(', '))
      } catch (error) {
        process.exitCode = 1
        console.error(error.message)
      } finally {
        await instance.close()
      }
    }
  } finally {
    server.closeAllConnections()
    server.close()
  }
} finally {
  rmSync(root, { recursive: true, force: true })
}
