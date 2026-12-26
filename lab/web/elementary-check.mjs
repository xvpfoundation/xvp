// After conformance-files.mjs --elementary, run from the repo root with a built SDK.
import assert from 'node:assert/strict'
import { existsSync, readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { parseArgs } from 'node:util'
import { chromium, firefox, webkit } from './browsers.mjs'
import { preview } from 'vite'

const { values } = parseArgs({
  options: {
    browser: { type: 'string', default: 'chrome' },
    sdk: { type: 'string', default: 'dist-web' },
  },
})
const engine = { chrome: chromium, firefox, webkit }[values.browser]
assert.ok([chromium, firefox, webkit].includes(engine), 'Use --browser chrome|firefox|webkit')
const clip = (name) => readFileSync('.lab/elementary/clips/' + name)

// Only this generated SPS layout. Clear timing_info_present_flag, remove
// the 65 timing bits and realign the remaining VUI fields and stop bit.
function untimed() {
  const sps = '00000167640015acd941e08fea6a020202'
  const bytes = (hex) => Buffer.from(hex, 'hex').toString('latin1')
  const timed = bytes(sps + '800000030080000018078b16cb')
  const parts = clip('clip.h264').toString('latin1').split(timed)
  assert.ok(parts.length > 1, 'Generated H.264 SPS layout changed')
  return Buffer.from(parts.join(bytes(sps + '0f162d96')), 'latin1')
}

// Set bit_rate_value to 1 Mbps and a finite vbv_delay on every picture.
// The resulting bitrate estimate exceeds the actual 144 / 24 seconds.
function estimated() {
  const data = clip('clip.mpeg2video')
  const start = Buffer.from([0, 0, 1])
  let pictures = 0
  for (let i = data.indexOf(start); i >= 0; i = data.indexOf(start, i + 4)) {
    if (data[i + 3] === 0xb3) data.writeUIntBE((2500 << 6) | (data[i + 10] & 63), i + 8, 3)
    if (data[i + 3] === 0) {
      const header = (data.readUInt32BE(i + 4) & 0xfff80007) | (25000 << 3)
      data.writeUInt32BE(header >>> 0, i + 4)
      pictures++
    }
  }
  assert.equal(pictures, 144)
  assert.ok((data.length * 8) / 1e6 > 6)
  return data
}

const cases = [
  ['clip.h264', 'h264'],
  ['clip.hevc', 'hevc'],
  ['clip.m4v', 'mpeg4'],
  ['clip.mpeg2video', 'mpeg2video'],
  ['nb.amr', 'amr_nb'],
  ['wb.amr', 'amr_wb'],
  ['clip.cbr', 'mpeg2video', estimated()],
  ['untimed H.264', null, untimed()],
]
const loas = '.lab/conformance/clips/aac_latm.loas'
if (existsSync(loas)) {
  const bytes = readFileSync(loas)
  cases.push(['LOAS', 'aac_latm', bytes, 7.04], ['truncated LOAS', null, bytes.subarray(0, -15)])
}
const host = await preview({
  configFile: false,
  build: { outDir: resolve(values.sdk) },
  preview: { host: '127.0.0.1', port: 0 },
})
const base = 'http://127.0.0.1:' + host.httpServer.address().port
async function group(browser, items) {
  const page = await browser.newPage()
  let body
  await page.route(base + '/clip', (route) =>
    route.fulfill({ body, contentType: 'application/octet-stream' }),
  )
  await page.route(base + '/check', (route) =>
    route.fulfill({ body: '<main></main>', contentType: 'text/html' }),
  )
  await page.goto(base + '/check')
  async function check(name, codec, bytes = clip(name), seconds = 6) {
    body = bytes
    const probe = page.evaluate(async () => {
      const { createPlayer } = await import('/index.js')
      window.player ??= await createPlayer(document.querySelector('main'))
      window.file = await (await fetch('/clip')).blob()
      return window.player.probe(window.file)
    })
    if (!codec) {
      await assert.rejects(probe, /Cannot read the media header|Choose media with a known duration/)
      return console.log(name, 'rejected as expected')
    }
    const info = await probe
    const video = name.startsWith('clip.')
    assert.deepEqual([info.codec, info.audioOnly, info.duration], [codec, !video, seconds])
    assert.equal(info.decoder, 'FFmpeg · WASM')
    if (video) assert.equal(info.fps, 24)
    await page.evaluate(async () => {
      await window.player.open(window.file, { protocol: 'file' })
      window.player.seek(3.25)
    })
    await page.waitForFunction(() => {
      const { state, message, currentTime } = window.player.playback
      if (state === 'error') throw Error(message)
      return state === 'paused' && currentTime === 3.25
    })
    const state = await page.evaluate(async () => {
      const player = window.player
      const before = player.playback
      if (!before.audioOnly) {
        const image = await player.thumbnail(before.duration, 160)
        if (!(image instanceof Blob) || image.type !== 'image/png') throw Error('Expected PNG')
        const bitmap = await createImageBitmap(image)
        bitmap.close()
        if (player.playback.presented !== before.presented) throw Error('Preview changed playback')
      }
      return player.playback
    })
    assert.equal(state.decoder, 'FFmpeg · WASM')
    assert.deepEqual([state.duration, state.state, state.currentTime], [seconds, 'paused', 3.25])
    console.log(name, 'passed')
  }
  for (const item of items) await check(...item)
  await page.evaluate(() => window.player.destroy())
}
try {
  const size = engine === chromium ? 4 : cases.length
  for (let i = 0; i < cases.length; i += size) {
    const browser = await engine.launch(engine === chromium ? { channel: 'chrome' } : {})
    await group(browser, cases.slice(i, i + size)).finally(() => browser.close())
  }
} finally {
  await host.close()
}
