import { test } from 'node:test'
import assert from 'node:assert/strict'
import { chromium } from 'playwright'
import { serve } from '../shared/server.mjs'
import { instrument, probe } from './probe.mjs'

test('software decoders can play and seek without native VP8, VP9, Opus, Vorbis or FLAC', async (t) => {
  const { base, cases, server } = await serve()
  t.after(() => {
    server.close()
    server.closeAllConnections()
  })
  const browser = await chromium.launch({ channel: 'chrome' })
  t.after(() => browser.close())
  for (const id of ['webm-vp8-vorbis', 'webm-vp9-opus', 'mkv-h264-flac']) {
    const page = await browser.newPage()
    try {
      await page.addInitScript(instrument)
      await page.goto(base + '/player')
      await page.locator('#stats').click()
      await page.locator('#state').filter({ hasText: 'paused' }).waitFor({ timeout: 8000 })
      await page.evaluate(() => {
        for (const decoder of [VideoDecoder, AudioDecoder])
          decoder.isConfigSupported = async (config) => ({ supported: false, config })
      })
      const result = await page.evaluate(
        probe,
        cases.find((item) => item.id === id),
      )
      assert.equal(result.status, 'pass', id + ' • ' + result.reason)
      assert.equal(result.decoder, 'FFmpeg · WASM')
      assert.ok(result.peak > 0.001 && result.seekPeak > 0.001)
    } finally {
      await page.close()
    }
  }
})

test('software 10-bit video survives a browser that only accepts 8-bit planar frames', async (t) => {
  const { base, cases, server } = await serve()
  t.after(() => {
    server.close()
    server.closeAllConnections()
  })
  const browser = await chromium.launch({ channel: 'chrome' })
  t.after(() => browser.close())
  const page = await browser.newPage()
  await page.addInitScript(instrument)
  let rejections = 0
  page.on('console', (message) => {
    if (message.text() === 'I420P10 rejected') rejections++
  })
  await page.route('**/codecs/ffmpeg.mjs', async (route) => {
    const response = await route.fetch()
    const shim = `
      self.VideoFrame = class extends VideoFrame {
        constructor(data, init) {
          if (init?.format === 'I420P10') {
            console.info('I420P10 rejected')
            throw new TypeError('Unsupported pixel format')
          }
          super(data, init)
        }
      };
    `
    await route.fulfill({ response, body: shim + (await response.text()) })
  })
  await page.goto(base + '/player')
  await page.locator('#stats').click()
  await page.locator('#state').filter({ hasText: 'paused' }).waitFor({ timeout: 8000 })
  const fixture = cases.find((item) => item.id === 'smpte2084')
  const result = await page.evaluate(probe, { ...fixture, software: true })
  assert.equal(result.status, 'pass', result.reason)
  assert.equal(result.decoder, 'FFmpeg · WASM')
  // Each seek starts a fresh reader. Only the initial capability probe should fail.
  assert.equal(rejections, 2)
})
