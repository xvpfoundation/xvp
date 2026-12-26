// Optional after npm run build. Run `node --test lab/web/extra-codecs.mjs`
// with XVP_BROWSER=chrome (default), firefox or webkit. Some FFmpeg builds
// omit these encoders. Keep their fixtures and results outside the catalogue.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { chromium, firefox, webkit } from './browsers.mjs'
import { preview } from 'vite'
import { instrument, probe } from './probe.mjs'
import { cases, generate } from '../shared/extra-fixtures.mjs'

test('optional software decoders play and seek', { timeout: cases.length * 30000 }, async (t) => {
  const encoders = execFileSync('ffmpeg', ['-hide_banner', '-encoders'], { encoding: 'utf8' })
  const dir = mkdtempSync(join(tmpdir(), 'xvp-extra-'))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  // Serve the built app directly. The normal lab server generates its full
  // catalogue on a cold machine, even for an unrelated selection of files.
  const host = await preview({ configFile: false, preview: { host: '127.0.0.1', port: 0 } })
  t.after(() => host.close())
  const base = 'http://127.0.0.1:' + host.httpServer.address().port
  const engine = process.env.XVP_BROWSER ?? 'chrome'
  const driver = { chrome: chromium, firefox, webkit }[engine]
  assert.ok(driver, 'Set XVP_BROWSER to chrome, firefox or webkit.')
  for (const item of cases) {
    const { codec, encoder = codec, extension, video } = item
    await t.test(engine + ' ' + codec + ' in ' + extension, async (sub) => {
      if (!new RegExp(`^\\s*[VA]\\S+\\s+${encoder}\\s`, 'm').test(encoders))
        return sub.skip('FFmpeg lacks the ' + encoder + ' encoder')
      const name = codec + '.' + extension
      const file = join(dir, name)
      generate(file, item)
      // Isolate each decoder. Losing a browser during one probe must not
      // turn every remaining format into a launch failure.
      const browser = await driver.launch(engine === 'chrome' ? { channel: 'chrome' } : {})
      sub.after(() => browser.close())
      const page = await browser.newPage()
      const path = '/extra-codecs/' + name
      await page.route(base + path, (route) =>
        route.fulfill({ path: file, contentType: 'application/octet-stream' }),
      )
      await page.addInitScript(instrument)
      await page.goto(base)
      // The stats button exists before asynchronous WASM startup attaches
      // its click handler. Wait on the sample's state even while it is hidden.
      await page.locator('#state').filter({ hasText: 'paused' }).waitFor({
        state: 'attached',
        timeout: 15000,
      })
      await page.locator('#stats').click()
      const result = await page.evaluate(probe, {
        id: codec,
        path,
        video: video ? codec : 'none',
        audio: video ? 'none' : codec,
        stamped: video,
        protocol: 'file',
        software: true,
      })
      assert.equal(result.status, 'pass', JSON.stringify(result))
      assert.equal(result.decoder, 'FFmpeg · WASM')
      if (video) assert.ok(result.motion && Math.abs(result.pictureSeconds - 3.25) <= 0.25)
      else assert.ok(result.peak > 0.001 && result.seekPeak > 0.001)
    })
  }
})
