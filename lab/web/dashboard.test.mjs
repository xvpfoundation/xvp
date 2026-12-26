import { test, after } from 'node:test'
import assert from 'node:assert/strict'
import { chromium } from 'playwright'
import { instrument, probe } from './probe.mjs'
import { serve } from '../shared/server.mjs'
import { matrix } from '../shared/codec-matrix.mjs'

const { server, base, cases } = await serve()
after(() => {
  server.close()
  server.closeAllConnections()
})
async function freshPage(t, options) {
  const browser = await chromium.launch({ channel: 'chrome' })
  t.after(() => browser.close())
  return browser.newPage(options)
}

// A stable scrollbar gutter occupies layout space even if Chrome reports
// clientWidth equal to innerWidth. Compare to the actual root box instead.
async function checkPageWidth(page, width) {
  const size = await page.evaluate(() => {
    const root = document.documentElement
    return { viewport: innerWidth, layout: root.offsetWidth, content: root.scrollWidth }
  })
  assert.equal(size.viewport, width)
  assert.ok(size.layout > 0 && size.layout <= width)
  assert.equal(size.content, size.layout, 'Horizontal overflow')
}

test('even one pixel of horizontal overflow inside the scrollbar gutter fails', async (t) => {
  const page = await freshPage(t, { viewport: { width: 390, height: 844 } })
  await page.goto(base)
  await page.locator('tbody tr:visible').first().waitFor()
  await checkPageWidth(page, 390)
  await page.evaluate(() => {
    document.body.style.width = 'calc(100% + 1px)'
  })
  await assert.rejects(checkPageWidth(page, 390), /Horizontal overflow/)
})

/** Open the player's settings at one of their pages. */
async function settings(page, ...names) {
  await page.locator('#stage').hover({ position: { x: 40, y: 90 } })
  await page.locator('#settings').click()
  for (const name of names)
    await page
      .locator('#menu')
      .getByRole('menuitem', { name: new RegExp('^' + name) })
      .click()
}
const choose = (page, name) =>
  page.locator('#menu').getByRole('menuitemradio', { name, exact: true }).click()

async function openProbe(t) {
  const page = await freshPage(t)
  await page.addInitScript(instrument)
  await page.goto(base + '/player')
  await page.locator('#stats').click()
  await page.locator('#state').filter({ hasText: 'paused' }).waitFor({ timeout: 8000 })
  return page
}

test('the lab observes audio but sends silence to the destination', async (t) => {
  const page = await openProbe(t)
  const result = await page.evaluate(async () => {
    const audio = new OfflineAudioContext(1, 8192, 48000)
    const signal = audio.createOscillator()
    signal.connect(audio.createGain()).connect(audio.destination)
    signal.start()
    const output = await audio.startRendering()
    const samples = new Float32Array(window.meter.fftSize)
    window.meter.getFloatTimeDomainData(samples)
    return {
      signal: samples.some((sample) => Math.abs(sample) > 0.1),
      silent: output.getChannelData(0).every((sample) => sample === 0),
    }
  })
  assert.deepEqual(result, { signal: true, silent: true })
})

test('software playback produces a new picture and sound after a URL seek', async (t) => {
  const page = await openProbe(t)
  await page.evaluate(() => {
    for (const decoder of [VideoDecoder, AudioDecoder])
      decoder.isConfigSupported = async (config) => ({ supported: false, config })
  })
  for (const id of ['mkv-mpeg2video-dts', 'ts-hevc-aac']) {
    const result = await page.evaluate(
      probe,
      cases.find((item) => item.id === id),
    )
    assert.equal(result.status, 'pass', id + ' • ' + result.reason)
    assert.equal(result.decoder, 'FFmpeg · WASM')
    assert.ok(result.firstFrameMs > 0)
    assert.ok(result.peak > 0.001 && result.seekPeak > 0.001)
    assert.ok(Math.abs(result.pictureSeconds - 3.25) <= 0.25)
  }
})

test('the lab measures the target picture even when the clock settles first', async (t) => {
  const page = await openProbe(t)
  await page.locator('#seek').evaluate((slider) => {
    const draw = CanvasRenderingContext2D.prototype.drawImage
    slider.addEventListener(
      'change',
      () => {
        let stale = 3
        CanvasRenderingContext2D.prototype.drawImage = function (source, ...args) {
          if (source instanceof HTMLVideoElement && stale-- > 0) return
          draw.call(this, source, ...args)
        }
      },
      { once: true },
    )
  })
  const result = await page.evaluate(
    probe,
    cases.find((item) => item.id === 'dash'),
  )
  assert.equal(result.status, 'pass', result.reason)
  assert.ok(result.firstFrameMs > 0)
  assert.equal(result.staleSeekFrames, 3)
  assert.ok(result.seekMs > result.seekClockMs)
  assert.ok(Math.abs(result.pictureSeconds - 3.25) <= 0.25)
})

test('the lab rejects a permanently stale picture after the seek clock advances', async (t) => {
  const page = await openProbe(t)
  await page.locator('#seek').evaluate((slider) => {
    slider.addEventListener(
      'change',
      () => {
        CanvasRenderingContext2D.prototype.drawImage = () => {}
      },
      { once: true },
    )
  })
  const result = await page.evaluate(
    probe,
    cases.find((item) => item.id === 'dash'),
  )
  assert.equal(result.status, 'fail')
  assert.match(result.reason, /Seek landed/)
  assert.ok(result.staleSeekFrames > 0)
})

test('a rejected stream cannot inherit a first frame from the recovery sample', async (t) => {
  const page = await openProbe(t)
  // Probe a corrupt input as if it were playable, enabling first-frame timing.
  const result = await page.evaluate(probe, {
    ...cases.find((item) => item.id === 'garbage'),
    video: 'h264',
    expect: 'play',
  })
  assert.equal(result.status, 'fail')
  assert.match(result.reason, /media header|known duration/)
  assert.equal(await page.locator('#name').textContent(), 'Night Signal')
  assert.ok(Number(await page.locator('#frames').textContent()) > 0)
  assert.equal(result.firstFrameMs, undefined)
})

test('the soak records a scripted pause and restores observation hooks', async (t) => {
  const page = await openProbe(t)
  await page.locator('#screen').evaluate((screen) => {
    window.pauseBefore = HTMLMediaElement.prototype.pause
    window.recordPlaybackSample = () => screen.querySelector('video').pause()
  })
  const result = await page.evaluate(probe, {
    ...cases.find((item) => item.id === 'live-hls'),
    soakMs: 5000,
  })
  assert.equal(result.status, 'fail')
  assert.ok(result.recent.at(-1).paused)
  assert.deepEqual(
    result.events.filter((e) => e.type.startsWith('pause')).map((e) => e.type),
    ['pause-call', 'pause'],
  )
  assert.ok(await page.evaluate(() => window.pauseBefore === HTMLMediaElement.prototype.pause))
})

test('a late audio return cannot erase the failed three-second observation', async (t) => {
  const page = await openProbe(t)
  await page.evaluate(() => {
    const read = AnalyserNode.prototype.getFloatTimeDomainData
    let start
    window.recordPlaybackSample = () => {
      start ??= performance.now()
    }
    AnalyserNode.prototype.getFloatTimeDomainData = function (samples) {
      read.call(this, samples)
      if (start !== undefined) {
        const elapsed = performance.now() - start
        // The first non-silent reading comes after the threshold. Force
        // the final short polling interval to straddle that exact boundary.
        if (elapsed < 2850) samples.fill(0)
        else if (elapsed < 3100) {
          while (performance.now() - start < 3100) {
            /* deliberate page stall */
          }
          samples[0] = 0.25
        }
      }
    }
  })
  const result = await page.evaluate(probe, {
    ...cases.find((item) => item.id === 'live-dash'),
    soakMs: 5000,
  })
  assert.equal(result.status, 'fail')
  assert.equal(result.reason, 'Missing sound during live soak')
  assert.ok(result.maxSoundGapMs >= 3000 && result.maxSampleGapMs < 3000)
  assert.ok(result.recent.length > 1 && result.recent.length <= 120)
  assert.ok(result.recent.at(-1).level > 0.001)
  assert.ok(result.recent.at(-1).audioTime > result.recent[0].audioTime)
})

test('a failed live rewind records both windows and stays a failure', async (t) => {
  const page = await openProbe(t)
  await page.locator('xvp-player').evaluate(({ player }) => {
    player.seek = () => {}
  })
  const result = await page.evaluate(
    probe,
    cases.find((item) => item.id === 'live-dash'),
  )
  assert.equal(result.status, 'fail')
  assert.match(result.reason, /Live rewind failed/)
  const { start, rewindRequested, rewindFailed, rewindMs } = result.replay
  assert.ok(rewindRequested.current > start.window[0] + 0.15)
  assert.ok(rewindFailed.window[1] >= start.window[1])
  assert.ok(rewindFailed.paused && rewindMs >= 4000)
  assert.equal(result.replay.rewound, undefined)
})

test('returning to the live clock without current video data fails', async (t) => {
  const page = await openProbe(t)
  await page.locator('xvp-player').evaluate(({ player, shadowRoot }) => {
    const { goLive } = player
    player.goLive = () => {
      goLive.call(player)
      Object.defineProperty(shadowRoot.querySelector('video'), 'readyState', {
        value: HTMLMediaElement.HAVE_METADATA,
      })
    }
  })
  const result = await page.evaluate(
    probe,
    cases.find((item) => item.id === 'live-dash'),
  )
  assert.equal(result.status, 'fail')
  assert.match(result.reason, /Return to live failed/)
  const { rewound, finished } = result.replay
  assert.ok(finished.current > rewound.current + 0.15)
  assert.equal(finished.ready, 1)
})

test('the lab rejects playback that loses audio only after seeking', async (t) => {
  const page = await openProbe(t)
  await page.locator('#seek').evaluate((slider) => {
    slider.addEventListener('change', () => slider.getRootNode().querySelector('#mute').click(), {
      once: true,
    })
  })
  const result = await page.evaluate(
    probe,
    cases.find((item) => item.id === 'mp4-h264-aac'),
  )
  assert.ok(result.peak > 0.001)
  assert.equal(result.status, 'fail')
  assert.match(result.reason, /Missing audio after seek/)
})

test('the dashboard follows a partial run without losing filters and stops at completion', async (t) => {
  const page = await freshPage(t)
  await page.clock.install()
  await page.clock.pauseAt(new Date(Date.now() + 60000))
  let requests = 0
  const results = ['mp4-h264-aac', 'mp4-h264-mp3'].map((id) => ({ id, status: 'pass' }))
  await page.route('**/report.json', (route) => {
    requests++
    return route.fulfill({
      json: {
        browser: 'chrome',
        version: '159',
        jobs: 1,
        mode: 'full',
        total: 2,
        results: results.slice(0, requests),
        finished: requests === 2 ? new Date().toISOString() : undefined,
      },
    })
  })
  await page.goto(base)
  const passed = page.locator('#counts button[data-status="pass"] b')
  await passed.filter({ hasText: '1' }).waitFor()
  await page.locator('#query').fill('mp4-h264-aac')
  await page.clock.runFor(3000)
  await passed.filter({ hasText: '2' }).waitFor()
  assert.equal(await page.locator('tbody tr:visible').count(), 1)
  await page.clock.fastForward(6000)
  assert.equal(requests, 2)
})

test('the software matrix scopes the dashboard, interactive defaults and exported report', async (t) => {
  const page = await freshPage(t, { viewport: { width: 390, height: 844 } })
  await page.route('**/report.json?source=matrix-installed-safari', (route) =>
    route.fulfill({
      json: {
        browser: 'safari',
        version: '27.3',
        jobs: 1,
        mode: 'selection',
        software: true,
        total: matrix.length,
        finished: new Date().toISOString(),
        results: matrix.map((id) => ({ id, status: 'pass', decoder: 'FFmpeg · WASM' })),
      },
    }),
  )
  await page.goto(base)
  const source = page.locator('#report-source')
  await source.selectOption('matrix-installed-safari')
  await page.locator('#environment').filter({ hasText: 'WASM matrix' }).waitFor()
  assert.equal(
    await page.locator('#download').getAttribute('href'),
    '/report.json?source=matrix-installed-safari',
  )
  assert.equal(await page.locator('tbody tr:visible').count(), matrix.length)
  assert.equal(await page.locator('#matches').textContent(), '54 of 54 cases')
  assert.equal(await page.locator('#software').inputValue(), 'wasm')
  await checkPageWidth(page, 390)
  await page.locator('#query').fill('h261')
  assert.equal(await page.locator('tbody tr:visible').count(), 1)
  await source.selectOption('chrome')
  await page.locator('#summary dt').filter({ hasText: 'Test cases' }).waitFor()
  assert.equal(await page.locator('tbody tr:visible').count(), cases.length)
  assert.equal(await page.locator('#download').getAttribute('href'), '/report.json')
})

test('decoder search separates mixed playback from full software decoding', async (t) => {
  const page = await freshPage(t, { viewport: { width: 390, height: 844 } })
  const results = [
    { id: 'mkv-mpeg2video-opus', decoder: 'WASM video + WebCodecs' },
    { id: 'mkv-mpeg2video-dts', decoder: 'FFmpeg · WASM' },
    { id: 'mp4-h264-ac3', decoder: 'WebCodecs + WASM audio' },
  ].map((item) => ({ ...item, status: 'pass', reason: 'Playback and seek' }))
  await page.route('**/report.json', (route) =>
    route.fulfill({ json: { results, browser: 'chrome', version: '159', jobs: 2, total: 3 } }),
  )
  await page.goto(base)
  await page.locator('#counts button').first().waitFor()
  await page.locator('#coverage').waitFor()
  assert.equal(
    await page.locator('#coverage').textContent(),
    'Passing files cover 2 video codecs and 3 audio codecs.',
  )
  await page.locator('#video').selectOption('mpeg2video')
  await page.locator('#audio').selectOption('dts')
  assert.equal(await page.locator('tbody tr:visible').count(), 1)
  await page.locator('#reset').click()
  for (const [index, term] of ['WASM video', 'FFmpeg', 'WASM audio'].entries()) {
    await page.locator('#query').fill(term)
    const matches = page.locator('tbody tr:visible')
    assert.equal(await matches.count(), 1)
    assert.equal(await matches.locator('.result small').textContent(), results[index].decoder)
    await checkPageWidth(page, 390)
  }
})

test('dashboard filters, sorts, copies and opens the actual player on mobile', async (t) => {
  const page = await freshPage(t)
  await page.addInitScript(() => {
    navigator.clipboard.writeText = async (url) => {
      window.copiedURL = url
    }
  })
  page.setDefaultTimeout(10000)
  const errors = []
  page.on('pageerror', (error) => errors.push(error.message))
  await page.goto(base)
  await page.locator('#counts button').first().waitFor()
  const rows = page.locator('tbody tr:visible')
  assert.equal(await rows.count(), cases.length)
  const fixture = page.getByRole('button', { name: 'Fixture', exact: true })
  await fixture.click()
  assert.equal(await page.locator('[aria-sort]').getAttribute('aria-sort'), 'ascending')
  await fixture.click()
  assert.equal(await page.locator('[aria-sort]').getAttribute('aria-sort'), 'descending')
  await page.setViewportSize({ width: 390, height: 844 })
  await checkPageWidth(page, 390)
  await page.locator('#format').selectOption('webm')
  await page.locator('#query').fill('VP9 opus')
  assert.equal(await rows.count(), 1)
  await page.getByRole('button', { name: 'Copy URL for webm-vp9-opus' }).click()
  await page.waitForFunction(() =>
    document.querySelector('#notice').textContent.startsWith('Copied'),
  )
  assert.equal(await page.evaluate(() => window.copiedURL), base + '/media/webm-vp9-opus.webm')
  await page.getByRole('button', { name: 'Open webm-vp9-opus' }).click()
  const player = page.frameLocator('iframe')
  await player.locator('#format').filter({ hasText: /VP9/i }).waitFor()
  await player.locator('#play').click()
  await player.locator('#current').filter({ hasText: '0:01' }).waitFor()
  await page.locator('#close').click()
  await page.locator('iframe').waitFor({ state: 'detached' })
  await page.locator('#reset').click()
  assert.equal(await rows.count(), cases.length)
  assert.deepEqual(errors, [])
})

test('interrupted loads and seek storms leave only the final source and picture', async (t) => {
  const page = await freshPage(t)
  const errors = []
  page.on('pageerror', (error) => errors.push(error.message))
  await page.goto(base + '/player')
  await page.locator('#stats').click()
  const paused = () =>
    page.waitForFunction(() => document.querySelector('#state').textContent === 'paused', null, {
      timeout: 8000,
    })
  await paused()
  await page.evaluate(async () => {
    for (const path of [
      '/network/slow.mp4',
      '/live.m3u8',
      '/channel.ts',
      '/media/truncated.mp4',
      '/media/mp4-h264-aac.mp4',
    ]) {
      document.querySelector('#url-open').click()
      document.querySelector('#url').value = location.origin + path
      document.querySelector('#url-dialog form').requestSubmit()
      await new Promise((resolve) => requestAnimationFrame(resolve))
    }
  })
  await paused()
  for (const target of [4.5, 1.5, 3.5]) {
    await page.locator('#seek').evaluate(async (slider, destination) => {
      for (const value of [0.2, 5.6, 2.1, 0.5, 5.9, 0, destination]) {
        slider.valueAsNumber = value
        slider.dispatchEvent(new Event('input'))
        slider.dispatchEvent(new Event('change'))
        await new Promise((resolve) => requestAnimationFrame(resolve))
      }
    }, target)
    await paused()
    const actual = await page.locator('#screen canvas').evaluate((canvas) => {
      const ctx = canvas.getContext('2d')
      let time = 0
      for (let i = 0; i < 5; i++)
        if (ctx.getImageData(12 + 24 * i, 12, 1, 1).data[0] > 128) time += 2 ** i / 4
      return time
    })
    assert.ok(Math.abs(actual - target) <= 0.25, 'Expected ' + target + ' seconds, got ' + actual)
  }
  assert.equal(await page.locator('video').count(), 0)
  await page.locator('#play').click()
  await page.locator('#current').filter({ hasText: '0:04' }).waitFor({ timeout: 5000 })
  assert.deepEqual(errors, [])
})

test('DASH can hand off to an M3U list, a live channel, then a file', async (t) => {
  const page = await openProbe(t)
  const errors = []
  page.on('pageerror', (error) => errors.push(error.message))
  for (const id of ['dash', 'playlist']) {
    const result = await page.evaluate(
      probe,
      cases.find((item) => item.id === id),
    )
    assert.equal(result.status, 'pass', id + ' • ' + result.reason)
    assert.equal(await page.locator('video').count(), 1)
  }
  await page.locator('#entry').selectOption({ label: 'Live' })
  await page.locator('#format').filter({ hasText: 'Live' }).waitFor({ timeout: 8000 })
  await page.locator('#play').click({ timeout: 8000 })
  await page.locator('#state').filter({ hasText: 'playing' }).waitFor({ timeout: 8000 })
  await page.locator('#go-live').waitFor({ state: 'visible', timeout: 4000 })
  // Twelve seconds of the past are no reason for a timeline.
  assert.ok(await page.locator('#timeline').isHidden())
  await page.locator('#sample').click()
  assert.ok(await page.locator('#go-live').isHidden())
  await page.locator('#state').filter({ hasText: 'paused' }).waitFor({ timeout: 8000 })
  assert.equal(await page.locator('video').count(), 0)
  assert.ok(await page.locator('#entry').isHidden())
  assert.deepEqual(errors, [])
})

test('player library filters, saves, switches decoder and resets picture settings', async (t) => {
  const page = await freshPage(t)
  page.setDefaultTimeout(10000)
  const errors = []
  page.on('pageerror', (e) => errors.push(e.message))
  await page.goto(base + '/player?case=webm-vp9-opus')
  await page.locator('#format').filter({ hasText: /VP9/i }).waitFor()
  assert.equal(await page.locator('#case-count').textContent(), String(cases.length))
  await page.locator('#case-search').fill('webm vp9 opus')
  assert.equal(await page.locator('.fixture').count(), 1)
  await page.getByRole('button', { name: 'Save webm-vp9-opus' }).click()
  await page.locator('#tools').click()
  await page.locator('#repeat-start').fill('2')
  await page.locator('#repeat-end').fill('1')
  await page.locator('#repeat-section').click()
  assert.match(await page.locator('#track-error').textContent(), /increasing interval/)
  await page.locator('#repeat-end').fill('3')
  await page.locator('#repeat-section').click()
  assert.equal(await page.locator('#repeat-section').getAttribute('aria-pressed'), 'true')
  await page.locator('#current').filter({ hasText: '0:02' }).waitFor()
  await settings(page, 'More', 'Picture')
  const closer = page.locator('#menu').getByRole('menuitem', { name: /^Zoom \+/ })
  for (let step = 0; step < 2; step++) await closer.click()
  assert.match(
    await page.locator('#screen canvas').evaluate((el) => el.style.transform),
    /scale\(1.5/,
  )
  await page.keyboard.press('Escape')
  await page.locator('#decode-mode').selectOption('software')
  await page.locator('#decoder-summary').filter({ hasText: 'FFmpeg' }).waitFor()
  // The name of the decoder can be there before its picture is.
  await page.locator('#screen canvas:not([style*="scale"])').waitFor({ state: 'attached' })
  assert.equal(await page.locator('#repeat-section').getAttribute('aria-pressed'), 'false')
  await page.reload()
  await page
    .locator('#case-count')
    .filter({ hasText: String(cases.length) })
    .waitFor()
  await page.locator('[data-scope=saved]').click()
  assert.equal(await page.locator('.fixture .source').getAttribute('title'), 'webm-vp9-opus')
  await page.locator('[data-scope=stream]').click()
  await page.locator('#filter-toggle').click()
  await page.locator('#case-format').selectOption('DASH')
  await page.locator('#next-case').click()
  await page.locator('#name').filter({ hasText: 'MPEG-DASH' }).waitFor()
  await page.locator('#next-case').click()
  await page.locator('#name').filter({ hasText: 'Live DASH' }).waitFor()
  await page.locator('#go-live').waitFor()
  await page.locator('#prev-case').click()
  await page.locator('#name').filter({ hasText: 'MPEG-DASH' }).waitFor()
  await page.locator('#tools:enabled').click()
  for (const width of [320, 390, 768, 1024, 1366]) {
    await page.setViewportSize({ width, height: 800 })
    await checkPageWidth(page, width)
  }
  assert.deepEqual(errors, [])
})

test('adaptive URL settings filter the first requests and picture controls reset on mobile', async (t) => {
  const page = await freshPage(t, { viewport: { width: 390, height: 844 } })
  page.setDefaultTimeout(7000)
  const paths = []
  page.on('request', (req) => paths.push(new URL(req.url()).pathname))
  await page.goto(base + '/player')
  await page.locator('#tools:enabled').waitFor()
  const row = (name) => page.locator('#menu').getByRole('menuitem', { name })
  const shape = async () => {
    const { width, height } = await page.locator('#screen canvas').boundingBox()
    return width / height
  }
  await settings(page, 'More', 'Picture', 'Aspect ratio')
  await choose(page, '4:3')
  assert.ok(Math.abs((await shape()) - 4 / 3) < 0.01)
  await settings(page, 'More', 'Picture', 'Fit')
  await choose(page, 'Stretch')
  await settings(page, 'More', 'Picture')
  await row('Aspect ratio').filter({ hasText: 'Original' }).click()
  await choose(page, '21:9')
  await settings(page, 'More', 'Picture')
  await row('Fit').filter({ hasText: 'Whole picture' }).waitFor()
  await page.keyboard.press('Escape')
  await page.locator('#url-open').click()
  const options = page.locator('#stream-preferences')
  assert.equal(await options.isVisible(), false)
  await page.locator('#url').fill(base + '/media/ladder.mpd')
  await options.waitFor()
  const language = page.locator('#audio-language')
  const cap = page.locator('#max-bitrate')
  await cap.fill('120')
  await language.fill('!invalid')
  await page.locator('#url-dialog [type=submit]').click()
  assert.equal(await language.getAttribute('aria-invalid'), 'true')
  await language.fill('fra')
  assert.equal(await language.getAttribute('aria-invalid'), 'false')
  for (const width of [320, 390, 1280]) {
    await page.setViewportSize({ width, height: 800 })
    assert.ok(await page.locator('#url-dialog').evaluate((d) => d.scrollWidth <= d.clientWidth))
  }
  await page.locator('#url-dialog [type=submit]').click()
  await page.waitForFunction(
    (screen) => screen.querySelector('video')?.readyState >= 2,
    await page.locator('#screen').elementHandle(),
  )
  await settings(page, 'More', 'Picture')
  await row('Aspect ratio').filter({ hasText: 'Original' }).waitFor()
  await page.keyboard.press('Escape')
  assert.ok(paths.some((p) => p.endsWith('/abr-3-1.m4s')))
  assert.ok(!paths.some((p) => /abr-[12]-/.test(p)))
  await page.locator('#url-open').click()
  await page.locator('#protocol').selectOption('hls')
  assert.equal(await language.inputValue(), '')
  assert.equal(await cap.inputValue(), '')
})

test('in-browser checks export an isolated repeat run and cancel an active stream', async (t) => {
  const page = await freshPage(t)
  page.setDefaultTimeout(20000)
  const errors = []
  page.on('pageerror', (e) => errors.push(e.message))
  await page.goto(base)
  await page.locator('#query').fill('webm vp9 opus')
  await page.locator('#configure').click()
  await page.locator('#repeat').selectOption('2')
  await page.locator('#software').selectOption('wasm')
  await page.locator('#start').click()
  await page.locator('#run-title').filter({ hasText: 'Run complete' }).waitFor()
  const report = await page
    .locator('#download')
    .evaluate(async (link) => (await fetch(link.href)).json())
  assert.deepEqual(report.selection, ['webm-vp9-opus'])
  await page.locator('#show-selection').click()
  assert.equal(await page.locator('tbody tr:visible').count(), 1)
  assert.equal(await page.locator('#query').inputValue(), '')
  assert.deepEqual(
    report.results.map((r) => [r.status, r.iteration, r.decoder]),
    [
      ['pass', 1, 'FFmpeg · WASM'],
      ['pass', 2, 'FFmpeg · WASM'],
    ],
  )
  await page.locator('#reset').click()
  await page.locator('[data-set=live]').click()
  assert.equal(
    await page.locator('tbody tr:visible').count(),
    cases.filter((item) => item.live).length,
  )
  await page.getByRole('button', { name: 'Run live-hls', exact: true }).click()
  await page.locator('#start').click()
  await page.locator('#runner iframe').waitFor()
  await page.locator('#stop').click()
  await page.locator('#run-title').filter({ hasText: 'Run stopped' }).waitFor()
  assert.equal(await page.locator('iframe').count(), 0)
  await page.locator('#refresh').click()
  assert.equal(await page.locator('#download').getAttribute('href'), '/report.json')
  assert.deepEqual(errors, [])
})

test('player and lab share one header and keep their field heights across breakpoints', async (t) => {
  const page = await freshPage(t, { hasTouch: true, reducedMotion: 'reduce' })
  const sizes = [320, 360, 361, 390, 560, 561, 760, 761, 768, 1024, 1440, 1920]
  async function measure(path, current, field, height) {
    await page.goto(base + path)
    await page.locator(field).waitFor()
    const nav = page.getByRole('navigation', { name: 'Workspace' })
    assert.deepEqual(await nav.getByRole('link').allTextContents(), ['Player', 'Test lab'])
    assert.equal(await nav.locator('[aria-current=page]').innerText(), current)
    assert.equal(await page.getByRole('heading', { level: 1 }).count(), 1)
    const layouts = []
    for (const width of sizes) {
      await page.setViewportSize({ width, height: 700 })
      const header = await page.locator('header').boundingBox()
      const layout = [header]
      for (const selector of [
        '.brand img',
        'nav a:first-child',
        'nav a:last-child',
        'header .primary',
      ]) {
        const box = await page.locator(selector).boundingBox()
        assert.ok(
          box.x >= header.x && box.x + box.width <= header.x + header.width + 1,
          selector + ' at ' + width,
        )
        layout.push(box)
      }
      await checkPageWidth(page, width)
      assert.equal((await page.locator(field).boundingBox()).height, height)
      layouts.push(layout)
    }
    return layouts
  }
  const player = await measure('/player', 'Player', '#audio-track', 48)
  const lab = await measure('/', 'Test lab', '#format', 44)
  assert.deepEqual(lab, player)
})

test('compact results retain sorting, scoped headers and keyboard recovery', async (t) => {
  const page = await freshPage(t, { viewport: { width: 320, height: 640 }, hasTouch: true })
  page.setDefaultTimeout(8000)
  await page.goto(base)
  const order = page.getByRole('combobox', { name: 'Sort results' })
  await page.locator('#counts button').first().waitFor()
  const first = page.locator('tbody th').first()
  const initial = await first.getAttribute('data-value')
  await order.selectOption('0-descending')
  assert.equal(
    await page.getByRole('columnheader', { name: 'Fixture' }).getAttribute('aria-sort'),
    'descending',
  )
  assert.notEqual(await first.getAttribute('data-value'), initial)
  await order.selectOption('')
  assert.equal(await first.getAttribute('data-value'), initial)
  await page.locator('#query').fill('no-such-fixture')
  await page.getByRole('button', { name: 'Clear filters' }).press('Enter')
  assert.equal(await page.locator('#query:focus').count(), 1)
  await page.locator('#configure').press('Enter')
  const decoder = await page.locator('#software').boundingBox()
  const repeat = await page.locator('#repeat').boundingBox()
  assert.equal(decoder.x, repeat.x)
  assert.equal(decoder.width, repeat.width)
  await page.keyboard.press('Escape')
  assert.equal(await page.locator('#configure:focus').count(), 1)
  for (const width of [320, 390, 768, 1024, 1200, 1440]) {
    await page.setViewportSize({ width, height: 640 })
    assert.equal(
      await page.locator('.scroll').evaluate((node) => node.scrollWidth - node.clientWidth),
      0,
    )
  }
})

test('failed catalogue request offers a retry without enabling an empty run', async (t) => {
  const page = await freshPage(t)
  await page.route('**/api/cases', (route) => route.fulfill({ status: 503 }), { times: 1 })
  await page.goto(base)
  await page.getByText('Test library unavailable.', { exact: false }).waitFor({ timeout: 5000 })
  assert.ok(await page.locator('#configure').isDisabled())
  await page.getByRole('button', { name: 'Retry' }).click()
  await page.locator('tbody tr').first().waitFor({ timeout: 5000 })
  assert.equal(await page.locator('tbody tr').count(), cases.length)
})
