import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { chromium, firefox, webkit } from './browsers.mjs'
import { instrument, probe } from './probe.mjs'
import { serve } from '../shared/server.mjs'

test('speech formats produce sound before and after seeking', async (t) => {
  const { base, server } = await serve()
  t.after(() => {
    server.close()
    server.closeAllConnections()
  })
  const engine = process.env.XVP_BROWSER ?? 'chrome'
  const browser = await { chrome: chromium, firefox, webkit }[engine].launch(
    engine === 'chrome' ? { channel: 'chrome' } : {},
  )
  t.after(() => browser.close())
  for (const [name, codec, rate] of [
    ['amr-nb.3gp', 'amr_nb', 8000],
    ['amr-wb.3gp', 'amr_wb', 16000],
    ['gsm.mov', 'gsm', 8000],
    ['gsm-ms.wav', 'gsm_ms', 8000],
    ['speex.flv', 'speex', 16000],
  ]) {
    const file = 'samples/speech/' + name
    const { streams } = JSON.parse(
      execFileSync('ffprobe', [
        '-v',
        'error',
        '-show_entries',
        'stream=codec_name,channels,sample_rate',
        '-of',
        'json',
        file,
      ]),
    )
    assert.deepEqual(streams, [{ codec_name: codec, channels: 1, sample_rate: String(rate) }])
    const page = await browser.newPage()
    try {
      const path = '/speech/' + name
      await page.route(base + path, (route) =>
        route.fulfill({ body: readFileSync(file), contentType: 'application/octet-stream' }),
      )
      await page.addInitScript(instrument)
      await page.goto(base + '/player')
      await page.locator('#stats').click()
      await page.locator('#state').filter({ hasText: 'paused' }).waitFor({ timeout: 10000 })
      const result = await page.evaluate(probe, {
        id: codec,
        path,
        video: 'none',
        audio: codec,
        protocol: 'file',
        software: true,
      })
      assert.equal(result.status, 'pass', name + ' ' + JSON.stringify(result))
    } finally {
      await page.close()
    }
  }
})
