import { ask, expect, loaded, loadSubtitles, test, toggle } from './browser.mjs'
import { cutSound } from './avi-media.mjs'
import { displaySet } from './test-bitmap.mjs'
import { encode } from './encode.mjs'
import { execFileSync } from 'node:child_process'
import { readFileSync, writeFileSync } from 'node:fs'

// Select only the tracks under test. Container conversions cannot all carry
// MP4 text subtitles or chapters.
const movie = [
  '-i',
  'samples/night-signal.mp4',
  '-map',
  '0:v:0',
  '-map',
  '0:a:0',
  '-map_chapters',
  '-1',
]
const errors = new WeakMap()
const decoderRequests = new WeakMap()
test.beforeEach(async ({ page }) => {
  const failures = []
  errors.set(page, failures)
  const requests = []
  decoderRequests.set(page, requests)
  page.on('request', (req) => {
    if (/\/codecs\/(ffmpeg|extra|av2)\.wasm/.test(req.url())) requests.push(req.url())
  })
  page.on('pageerror', (error) => failures.push(error.message))
  // Observe the signal after gain, immediately before the audio destination.
  await page.addInitScript(() => {
    const connect = GainNode.prototype.connect
    GainNode.prototype.connect = function (destination, ...args) {
      if (destination instanceof AudioDestinationNode) {
        window.meter = this.context.createAnalyser()
        connect.call(this, window.meter)
      }
      return connect.call(this, destination, ...args)
    }
  })
  await page.goto('/')
  await page.locator('#stats').click()
  await expect(page.locator('#state')).toHaveText('paused')
})
test.afterEach(({ page }) => {
  expect(errors.get(page)).toEqual([])
})

const peak = (page) =>
  page.evaluate(() => {
    const samples = new Float32Array(window.meter.fftSize)
    window.meter.getFloatTimeDomainData(samples)
    return Math.max(...samples)
  })
const picture = (page) =>
  page.evaluate(() => {
    const thumbnail = document.createElement('canvas')
    thumbnail.width = 64
    thumbnail.height = 36
    thumbnail.getContext('2d').drawImage(part('#screen canvas'), 0, 0, 64, 36)
    return thumbnail.toDataURL()
  })

test('real frames and audio advance, mute and pause', async ({ page }) => {
  const first = await picture(page)
  await expect(page.locator('#format')).toContainText('H.264')
  await page.locator('#start').click()
  await expect.poll(() => peak(page)).toBeGreaterThan(0.01)
  await expect.poll(() => picture(page)).not.toBe(first)
  await page.keyboard.press('m')
  await expect.poll(() => peak(page)).toBeLessThan(0.001)
  await page.keyboard.press('m')
  await expect.poll(() => peak(page)).toBeGreaterThan(0.01)
  await page.keyboard.press('k')
  await expect(page.locator('#state')).toHaveText('paused')
  await expect.poll(() => peak(page)).toBeLessThan(0.001)
})

test('stats controls wait for the WASM handlers', async ({ page }) => {
  const gate = Promise.withResolvers()
  await page.route('**/xvp_bg*.wasm', async (route) => {
    await gate.promise
    await route.continue()
  })
  const loading = page.waitForRequest('**/xvp_bg*.wasm')
  await page.reload({ waitUntil: 'domcontentloaded' })
  await loading
  const stats = page.locator('#stats')
  const copy = page.locator('#copy-stats')
  try {
    expect(await stats.isDisabled()).toBe(true)
    expect(await copy.isDisabled()).toBe(true)
  } finally {
    gate.resolve()
  }
  await stats.click()
  await expect(page.locator('#counters')).toBeVisible()
  await expect(copy).toBeEnabled()
  await expect(page.locator('#state')).toHaveText('paused')
})

test('both panels and copied stats flush on demand and on pause', async ({ page }) => {
  await expect(page.locator('#counters')).toBeVisible()
  await page.evaluate(() => {
    const context = part('#screen canvas').getContext('2d')
    const draw = context.drawImage
    window.count = Number(document.querySelector('#frames').textContent)
    context.drawImage = function (source, ...args) {
      draw.call(this, source, ...args)
      if (source instanceof VideoFrame) window.count++
    }
    Object.defineProperty(navigator, 'clipboard', {
      value: {
        async writeText(text) {
          window.copied = JSON.parse(text)
        },
      },
    })
  })
  await page.locator('#stats').click()
  await expect(page.locator('#counters')).toBeHidden()
  await toggle(page)
  await page.waitForFunction(() => window.count >= 8)
  const readings = await page.evaluate(() => {
    const read = () => [
      window.count,
      Number(document.querySelector('#frames').textContent),
      Number(document.querySelector('#frame-summary').textContent),
    ]
    document.querySelector('#stats').click()
    if (document.querySelector('#counters').hidden) throw Error('Stats did not open')
    const open = read()
    document.querySelector('#copy-stats').click()
    return [open, [...read(), Number(window.copied.frames)]]
  })
  await page.waitForFunction(() => window.count >= 14)
  await toggle(page)
  await expect(page.locator('#state')).toHaveText('paused')
  readings.push(
    await page.evaluate(() => [
      window.count,
      Number(document.querySelector('#frames').textContent),
      Number(document.querySelector('#frame-summary').textContent),
    ]),
  )
  for (const reading of readings) expect(new Set(reading).size, JSON.stringify(readings)).toBe(1)
})

test('a hidden tab can seek and resume when animation callbacks stop', async ({ page }) => {
  await page.evaluate(() => {
    Object.defineProperty(document, 'hidden', { configurable: true, value: true })
    window.savedAnimationFrame = window.requestAnimationFrame
    window.requestAnimationFrame = () => 0
    document.dispatchEvent(new Event('visibilitychange'))
  })
  await page.keyboard.press('ArrowRight')
  await expect.poll(() => page.locator('#current').textContent()).toBe('0:05')
  await expect.poll(() => page.locator('#state').textContent()).toBe('paused')
  await page.evaluate(() => part('#play').click())
  await expect.poll(() => peak(page)).toBeGreaterThan(0.001)
  await expect.poll(() => page.locator('#current').textContent()).not.toBe('0:05')
  const before = await picture(page)
  await page.evaluate(() => {
    window.requestAnimationFrame = window.savedAnimationFrame
    delete window.savedAnimationFrame
    delete document.hidden
    document.dispatchEvent(new Event('visibilitychange'))
  })
  await expect.poll(() => picture(page)).not.toBe(before)
  await expect(page.locator('#state')).toHaveText('playing')
})

test('latest seek wins, speed changes, end and replay', async ({ page }) => {
  const before = await picture(page)
  await page.keyboard.press('ArrowRight')
  await page.keyboard.press('ArrowRight')
  await page.keyboard.press('ArrowRight')
  await expect(page.locator('#current')).toHaveText('0:15')
  await expect(page.locator('#state')).toHaveText('paused')
  await expect.poll(() => picture(page)).not.toBe(before)
  await ask(page, ({ player }) => (player.playbackRate = 2))
  await toggle(page)
  await expect.poll(() => peak(page)).toBeGreaterThan(0.01)
  await page.locator('#seek').press('End')
  await expect(page.locator('#state')).toHaveText('ended')
  await expect(page.locator('#play')).toHaveAccessibleName('Replay')
  await page.locator('#play').click()
  await expect(page.locator('#current')).toHaveText('0:00')
  await expect(page.locator('#state')).toHaveText('playing')
})

test('bad file can be replaced without reloading the page', async ({ page }) => {
  await page
    .locator('#file')
    .setInputFiles({ name: 'invalid.mp4', mimeType: 'video/mp4', buffer: Buffer.from('invalid') })
  await expect(page.locator('#state')).toHaveText('error', { timeout: 18000 })
  await page.locator('#sample').click()
  await expect(page.locator('#frames')).toHaveText('1')
  await expect(page.locator('#state')).toHaveText('paused')
  await expect(page.locator('#name')).toHaveText('Night Signal')
})

for (const [file, opts] of [
  ['silent.mp4', ['-an', '-c:v', 'copy']],
  ['clip.webm', ['-vf', 'scale=320:180', '-c:v', 'libvpx-vp9', '-speed', '5', '-c:a', 'libopus']],
  ['clip.mkv', ['-c', 'copy']],
]) {
  test('open and play ' + file, async ({ page }, testInfo) => {
    const path = testInfo.outputPath(file)
    execFileSync('ffmpeg', ['-v', 'error', '-y', ...movie, '-t', '4', ...opts, path])
    await page.locator('#file').setInputFiles(path)
    await expect(page.locator('#name')).toHaveText(file)
    await expect(page.locator('#state')).toHaveText('paused')
    await toggle(page)
    await expect
      .poll(async () => Number(await page.locator('#frames').textContent()))
      .toBeGreaterThan(10)
    if (file !== 'silent.mp4') await expect.poll(() => peak(page)).toBeGreaterThan(0.01)
    await page.locator('#seek').press('End')
    await expect(page.locator('#state')).toHaveText('ended')
  })
}

test('keyboard help and fullscreen restore the controls', async ({ page }) => {
  await page.keyboard.press('?')
  await expect(page.getByRole('dialog')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(page.getByRole('dialog')).toBeHidden()
  await page.getByRole('button', { name: 'Enter fullscreen' }).click()
  await expect(page.getByRole('button', { name: 'Exit fullscreen' })).toBeVisible()
  await page.keyboard.press('f')
  await expect(page.getByRole('button', { name: 'Enter fullscreen' })).toBeVisible()
  await page.setViewportSize({ width: 375, height: 720 })
  await page.evaluate(() => scrollTo(0, 0))
  await expect(page.locator('#play')).toBeInViewport()
  const size = await page.evaluate(() => ({
    viewport: innerWidth,
    layout: document.documentElement.offsetWidth,
    content: document.documentElement.scrollWidth,
  }))
  expect(size.viewport).toBe(375)
  expect(size.layout).toBeGreaterThan(0)
  expect(size.layout).toBeLessThanOrEqual(size.viewport)
  expect(size.content).toBe(size.layout)
})

test('Matroska with a positive time origin opens at zero and seeks within its content', async ({
  page,
}, testInfo) => {
  const path = testInfo.outputPath('offset.mkv')
  execFileSync('ffmpeg', [
    '-v',
    'error',
    '-y',
    ...movie,
    '-t',
    '6',
    '-c',
    'copy',
    '-output_ts_offset',
    '12',
    path,
  ])
  await page.locator('#file').setInputFiles(path)
  await expect(page.locator('#name')).toHaveText('offset.mkv')
  await expect(page.locator('#state')).toHaveText('paused')
  expect(Number(await page.locator('#seek').getAttribute('max'))).toBeCloseTo(6, 0)
  const before = await picture(page)
  await page.keyboard.press('ArrowRight')
  await expect(page.locator('#current')).toHaveText('0:05')
  await expect(page.locator('#state')).toHaveText('paused')
  await expect.poll(() => picture(page)).not.toBe(before)
})

test('unindexed finite AVC transport streams start and seek from a preceding IDR', async ({
  page,
}, testInfo) => {
  const path = testInfo.outputPath('finite.ts')
  execFileSync('ffmpeg', ['-v', 'error', '-y', ...movie, '-t', '16', '-an', '-c:v', 'copy', path])
  await page.locator('#file').setInputFiles(path)
  await expect(page.locator('#name')).toHaveText('finite.ts')
  await expect(page.locator('#state')).toHaveText('paused')
  const before = await picture(page)
  await page.keyboard.press('ArrowRight')
  await page.keyboard.press('ArrowRight')
  await expect(page.locator('#current')).toHaveText('0:10')
  await expect(page.locator('#state')).toHaveText('paused')
  // The state can still be the one from before the seek.
  await expect.poll(() => picture(page)).not.toBe(before)
  await toggle(page)
  await expect(page.locator('#current')).toHaveText('0:11')
})

test('ALAC falls back to software when browser audio is unavailable', async ({
  page,
}, testInfo) => {
  const path = testInfo.outputPath('lossless.mov')
  execFileSync('ffmpeg', [
    '-v',
    'error',
    '-y',
    ...movie,
    '-t',
    '4',
    '-c:v',
    'copy',
    '-c:a',
    'alac',
    path,
  ])
  await page.evaluate(() => {
    const supported = AudioDecoder.isConfigSupported.bind(AudioDecoder)
    AudioDecoder.isConfigSupported = (config) =>
      config.codec.startsWith('mp4a')
        ? supported(config)
        : Promise.resolve({ supported: false, config })
  })
  await page.locator('#file').setInputFiles(path)
  await expect(page.locator('#decoder')).toContainText('WASM audio')
  await expect(page.locator('#state')).toHaveText('paused')
  await expect(page.locator('#audio-warning')).toBeEmpty()
  await toggle(page)
  await expect.poll(() => peak(page)).toBeGreaterThan(0.01)
  await page.locator('#sample').click()
  await expect(page.locator('#audio-warning')).toBeEmpty()
  await expect(page.locator('#state')).toHaveText('paused')
})

test('native seek stays lightweight and AC-3 loads its decoder on demand', async ({
  page,
}, testInfo) => {
  const wasm = decoderRequests.get(page)
  await page.keyboard.press('ArrowRight')
  await expect(page.locator('#current')).toHaveText('0:05')
  await expect(page.locator('#state')).toHaveText('paused')
  expect(wasm).toHaveLength(0)
  const path = testInfo.outputPath('ac3.mkv')
  execFileSync('ffmpeg', [
    '-v',
    'error',
    '-y',
    ...movie,
    '-t',
    '8',
    '-c:v',
    'copy',
    '-c:a',
    'ac3',
    path,
  ])
  await page.locator('#file').setInputFiles(path)
  await expect(page.locator('#decoder')).toHaveText('WebCodecs + XVP audio')
  await expect(page.locator('#state')).toHaveText('paused')
  expect(wasm).toHaveLength(0)
  await toggle(page)
  await expect.poll(() => peak(page)).toBeGreaterThan(0.01)
  await page.keyboard.press('ArrowRight')
  await expect(page.locator('#current')).toHaveText('0:05')
  await expect(page.locator('#current')).toHaveText('0:06')
  await expect.poll(() => peak(page)).toBeGreaterThan(0.01)
  await page.locator('#sample').click()
  await expect(page.locator('#decoder')).toHaveText('WebCodecs')
  await expect.poll(() => peak(page)).toBeLessThan(0.001)
})

test('AVI sound that is cut at any place plays in whole frames', async ({ page }, testInfo) => {
  const wasm = decoderRequests.get(page)
  const path = testInfo.outputPath('whole.avi')
  const tone = 'sine=frequency=440:sample_rate=48000,volume=4,aformat=channel_layouts=stereo'
  const tracks = ['-map', '0:v', '-map', '1:a', '-t', '8']
  const sound = ['-c:v', 'copy', '-c:a', 'libmp3lame', '-b:a', '128k', '-write_xing', '0']
  execFileSync('ffmpeg', [
    '-v',
    'error',
    '-y',
    '-i',
    'samples/night-signal.mp4',
    '-f',
    'lavfi',
    '-i',
    tone,
    ...tracks,
    ...sound,
    path,
  ])
  const file = testInfo.outputPath('tone.avi')
  writeFileSync(file, cutSound(readFileSync(path), 16000, 1001))
  await page.locator('#file').setInputFiles(file)
  await expect(page.locator('#name')).toHaveText('tone.avi')
  await expect(page.locator('#state')).toHaveText('paused')
  await expect(page.locator('#decoder')).toHaveText('WebCodecs')
  await toggle(page)
  await expect.poll(() => peak(page)).toBeGreaterThan(0.2)
  // A frame that is missing or incomplete leaves a hole of 24 ms in the tone.
  const steady = await page.evaluate(async () => {
    const samples = new Float32Array(1024)
    window.meter.fftSize = samples.length
    const levels = []
    const end = performance.now() + 1500
    while (performance.now() < end) {
      await new Promise(requestAnimationFrame)
      window.meter.getFloatTimeDomainData(samples)
      levels.push(Math.hypot(...samples))
    }
    return Math.min(...levels) / Math.max(...levels)
  })
  expect(steady).toBeGreaterThan(0.9)
  await page.keyboard.press('ArrowRight')
  await expect(page.locator('#current')).toHaveText('0:07')
  await expect.poll(() => peak(page)).toBeGreaterThan(0.2)
  expect(wasm).toHaveLength(0)
})

// Rust reads MP4, Matroska and AVI on the page. Other containers need a worker.
async function openInWorker(page, testInfo) {
  const path = testInfo.outputPath('clip.flv')
  execFileSync('ffmpeg', ['-v', 'error', '-y', ...movie, '-t', '12', '-c', 'copy', path])
  await page.locator('#file').setInputFiles(path)
  await expect(page.locator('#name')).toHaveText('clip.flv')
  await expect(page.locator('#state')).toHaveText('paused')
}

async function interruptVideoReader(page, failures) {
  await page.evaluate((count) => {
    window.readers = 0
    const post = Worker.prototype.postMessage
    Worker.prototype.postMessage = function (message, ...args) {
      if (message?.track === 'video' && ++window.readers <= count) {
        queueMicrotask(() => this.dispatchEvent(new ErrorEvent('error', { cancelable: true })))
        return
      }
      post.call(this, message, ...args)
    }
  }, failures)
}

test('a crashed reader reopens at the same seek without retiring the decoder', async ({
  page,
}, testInfo) => {
  await openInWorker(page, testInfo)
  await interruptVideoReader(page, 1)
  await page.keyboard.press('ArrowRight')
  await expect(page.locator('#current')).toHaveText('0:05')
  await expect(page.locator('#state')).toHaveText('paused')
  await expect(page.locator('#decoder')).toHaveText('WebCodecs')
  expect(await page.evaluate(() => window.readers)).toBe(2)
  await toggle(page)
  await expect.poll(() => peak(page)).toBeGreaterThan(0.01)
  await expect(page.locator('#current')).toHaveText('0:06')
})

test('repeated reader crashes stop after one restart and release both readers', async ({
  page,
}, testInfo) => {
  await openInWorker(page, testInfo)
  await interruptVideoReader(page, 10)
  await page.keyboard.press('ArrowRight')
  await expect(page.locator('#state')).toHaveText('error')
  await expect(page.locator('#audio-warning')).toContainText('worker')
  expect(await page.evaluate(() => window.readers)).toBe(2)
  await expect.poll(() => page.workers().length).toBe(0)
})

test('an unresponsive reader restarts during playback but an idle pause costs no retry', async ({
  page,
}, testInfo) => {
  await openInWorker(page, testInfo)
  await page.clock.install()
  await page.evaluate(() => {
    window.readers = window.asked = 0
    const post = Worker.prototype.postMessage
    let current
    Worker.prototype.postMessage = function (message, ...args) {
      window.asked++
      if (message?.track === 'video') {
        window.readers++
        if (!window.holdRead) current = this
      }
      if (this === current && message === null && window.holdRead) {
        window.blocked = true
        return
      }
      post.call(this, message, ...args)
    }
  })
  await page.keyboard.press('ArrowRight')
  await expect(page.locator('#current')).toHaveText('0:05')
  await expect(page.locator('#state')).toHaveText('paused')
  // The clock may only jump once every answer is there.
  const asked = () => page.evaluate(() => window.asked)
  let before
  await expect
    .poll(async () => before === (before = await asked()), { intervals: [400] })
    .toBe(true)
  // The seek itself can take a second reader, if the first one cannot move.
  const readers = await page.evaluate(() => window.readers)
  await page.clock.fastForward(25000)
  expect(await page.evaluate(() => window.readers)).toBe(readers)
  await page.evaluate(() => {
    window.holdRead = true
  })
  await toggle(page)
  await page.waitForFunction(() => window.blocked)
  await expect(page.locator('#state')).toHaveText('buffering')
  await page.clock.fastForward(21000)
  await expect.poll(() => page.evaluate(() => window.readers)).toBe(readers + 1)
  await expect(page.locator('#state')).toHaveText('playing')
  await expect.poll(() => peak(page)).toBeGreaterThan(0.01)
})

test('late native decoder rejection switches tracks once and preserves the seek', async ({
  page,
}) => {
  await page.evaluate(() => {
    window.failures = { video: 0, audio: 0 }
    VideoDecoder.prototype.configure = function () {
      window.failures.video++
      throw new DOMException('Simulated device failure', 'NotSupportedError')
    }
    AudioDecoder.prototype.configure = function () {
      window.failures.audio++
      throw new DOMException('Simulated device failure', 'NotSupportedError')
    }
  })
  await page.keyboard.press('ArrowRight')
  await expect(page.locator('#decoder')).toHaveText('FFmpeg · WASM')
  await expect(page.locator('#state')).toHaveText('paused')
  await expect(page.locator('#current')).toHaveText('0:05')
  await toggle(page)
  await expect.poll(() => peak(page)).toBeGreaterThan(0.01)
  await expect(page.locator('#current')).toHaveText('0:06')
  const attempts = await page.evaluate(() => window.failures)
  await page.keyboard.press('ArrowRight')
  await expect(page.locator('#current')).toHaveText('0:12')
  expect(await page.evaluate(() => window.failures)).toEqual(attempts)
  expect(attempts.video).toBeGreaterThan(0)
  expect(attempts.audio).toBeGreaterThan(0)
})

test('missing audio worker leaves playable video and an explicit warning', async ({
  page,
}, testInfo) => {
  const path = testInfo.outputPath('missing.mkv')
  encode([...movie, '-t', '4', '-c:v', 'copy', '-c:a', 'dca', '-strict', '-2', path])
  await page.route('**/codecs/ffmpeg.mjs', (route) => route.abort())
  await page.locator('#file').setInputFiles(path)
  await expect(page.locator('#audio-warning')).toContainText('DTS')
  await expect(page.locator('#state')).toHaveText('paused')
  await toggle(page)
  await expect(page.locator('#current')).toHaveText('0:01')
})

// A paused file can still be filling its original queues. Wait until it is
// done, and install the fault during the seek event, so that no earlier work
// counts against the decoder.
async function interruptDecoder(page, name, label) {
  await page.evaluate((kind) => {
    const { decode } = window[kind].prototype
    window.decodedAt = performance.now()
    window[kind].prototype.decode = function (chunk) {
      window.decodedAt = performance.now()
      return decode.call(this, chunk)
    }
  }, name)
  await page.waitForFunction(() => performance.now() - window.decodedAt > 400)
  await page.evaluate((kind) => {
    const calls = new Map()
    window.unanswered = () => [...calls].map(([decoder, count]) => [decoder.state, count])
    window.addEventListener(
      'keydown',
      () => {
        window[kind].prototype.decode = function () {
          calls.set(this, (calls.get(this) ?? 0) + 1)
        }
      },
      { once: true, capture: true },
    )
  }, name)
  await page.keyboard.press('ArrowRight')
  const decoder = expect(page.locator('#decoder'))
  if (name === 'VideoDecoder') await decoder.toContainText(label)
  else await decoder.toHaveText(label)
  expect(await page.evaluate(() => window.unanswered())).toEqual([['closed', 64]])
}

test('a decoder accepting packets without output falls back before reading the whole file', async ({
  page,
}) => {
  await interruptDecoder(page, 'VideoDecoder', 'WASM video')
  await expect(page.locator('#current')).toHaveText('0:05')
  await expect(page.locator('#state')).toHaveText('paused')
  const before = await picture(page)
  await toggle(page)
  await expect.poll(() => picture(page)).not.toBe(before)
})

test('a stalled native audio decoder falls back without replacing working video', async ({
  page,
}) => {
  await interruptDecoder(page, 'AudioDecoder', 'WebCodecs + WASM audio')
  await expect(page.locator('#state')).toHaveText('paused')
  await expect(page.locator('#current')).toHaveText('0:05')
  await toggle(page)
  await expect.poll(() => peak(page)).toBeGreaterThan(0.01)
})

test('file tracks, chapters and two caption sources survive seeks and clear on replacement', async ({
  page,
}) => {
  await page.locator('#file').setInputFiles('testdata/Tracks.mkv')
  await page.locator('#tools').click()
  await page.locator('#audio-track').selectOption('2')
  await expect(page.locator('#audio-track')).toHaveValue('2')
  await page.locator('#text-track').selectOption('3')
  await page.locator('#chapter').selectOption('2')
  await expect(page.locator('#current')).toHaveText('0:02')
  await toggle(page)
  const overlay = page.locator('[data-xvp-captions]')
  await expect(overlay).toHaveText('Second line')
  await toggle(page)
  const text = 'WEBVTT\n\n00:00.000 --> 00:04.000\n<img src=x onerror=alert()>مرحبا'
  expect(await loadSubtitles(page, text)).toBe('')
  await expect(overlay.locator('span')).toHaveText(['Second line', 'مرحبا'])
  await expect(overlay.locator('img')).toHaveCount(0)
  await page.locator('#sample').click()
  await expect(overlay).toBeEmpty()
  await expect(page.locator('#tool-panel')).toBeHidden()
})

test('WebVTT regions clip overflow in the requested direction without mixing boxes', async ({
  page,
}) => {
  const regions = ['news', 'chat'].map((name, i) =>
    [
      'REGION',
      'id:' + name,
      'width:40%',
      'lines:2',
      'regionanchor:0%,100%',
      'viewportanchor:' + (i ? 55 : 5) + '%,80%',
      i ? 'scroll:up' : '',
    ]
      .join('\n')
      .trim(),
  )
  const cues = ['news', 'chat'].flatMap((region) =>
    ['one', 'two', 'three'].map((line) => '00:00.000 --> 00:20.000 region:' + region + '\n' + line),
  )
  expect(await loadSubtitles(page, ['WEBVTT', ...regions, ...cues].join('\n\n'))).toBe('')
  const boxes = page.locator('[data-xvp-captions] span')
  await expect(boxes).toHaveCount(6)
  for (const width of [1100, 420]) {
    await page.setViewportSize({ width, height: 750 })
    const visible = await boxes.evaluateAll((elements) =>
      elements
        .filter((element) => {
          const parent = element.parentElement.getBoundingClientRect()
          const box = element.getBoundingClientRect()
          const middle = (box.top + box.bottom) / 2
          return middle > parent.top && middle < parent.bottom
        })
        .map((element) => element.textContent),
    )
    expect(visible).toEqual(['one', 'two', 'two', 'three'])
  }
})

test('frame stepping stays paused and audio adjustments resume with audible output', async ({
  page,
}) => {
  await page.locator('#tools').click()
  const before = await picture(page)
  await page.locator('#step-next').click()
  await expect.poll(() => picture(page)).not.toBe(before)
  await page.locator('#step-back').click()
  await expect(page.locator('#state')).toHaveText('paused')
  await expect.poll(() => picture(page)).toBe(before)
  await ask(page, ({ player: { sound } }) => {
    sound.setEqualizer('voice')
    sound.setDelay(0.16)
  })
  await expect(page.locator('#state')).toHaveText('paused')
  await toggle(page)
  await expect.poll(() => peak(page)).toBeGreaterThan(0.001)
  await ask(page, ({ player }) => player.sound.setDelay(-0.15))
  await expect(page.locator('#current')).toHaveText('0:01')
  await expect.poll(() => peak(page)).toBeGreaterThan(0.001)
})

// Playwright's WebKit offers the window, and then opens it for no video at all.
const windowless = async (page, browserName) =>
  browserName === 'webkit' || !(await page.evaluate(() => document.pictureInPictureEnabled))

test('Picture in Picture uses the window of the system and closes with its source', async ({
  page,
  browserName,
}) => {
  test.skip(await windowless(page, browserName), 'This browser has no floating window.')
  const button = page.locator('#pip')
  const floating = () => ask(page, ({ player }) => player.playback.pictureInPicture)
  // The browser's own window shows a video element, and this one gets every picture.
  const inWindow = () =>
    page.evaluate(() => {
      const { pictureInPictureElement } = document.querySelector('xvp-player').shadowRoot
      return pictureInPictureElement?.localName
    })
  await toggle(page)
  await button.click()
  await expect.poll(floating).toBe(true)
  expect(await inWindow()).toBe('video')
  await expect(button).toHaveAccessibleName('Exit Picture in Picture')
  const frames = Number(await page.locator('#frames').textContent())
  await expect
    .poll(async () => Number(await page.locator('#frames').textContent()))
    .toBeGreaterThan(frames + 10)

  // The window closes by its own button too, which only the browser can press.
  await page.evaluate(() => document.exitPictureInPicture())
  await expect.poll(floating).toBe(false)
  await expect(page.locator('#screen canvas')).toHaveCount(1)
  await expect(page.locator('#state')).toHaveText('playing')
  await expect(button).toHaveAccessibleName('Picture in Picture')

  await button.click()
  await expect.poll(floating).toBe(true)
  await page.locator('#file').setInputFiles('testdata/Tracks.mkv')
  await expect(page.locator('#name')).toHaveText('Tracks.mkv')
  await expect(page.locator('#state')).toHaveText('paused')
  await expect.poll(floating).toBe(false)
  expect(await inWindow()).toBeUndefined()
  await expect(page.locator('#screen canvas')).toHaveCount(1)
  await expect(page.locator('#away')).toBeHidden()
})

/** The shape of the video in the floating window, and which places across it have a picture. */
const inWindow = (page) =>
  page.evaluate(() => {
    const video = document.querySelector('xvp-player').shadowRoot.pictureInPictureElement
    if (!video) return
    const small = document.createElement('canvas')
    small.width = 64
    small.height = 36
    const ctx = small.getContext('2d')
    ctx.drawImage(video, 0, 0, 64, 36)
    const lit = (x) => Math.max(...ctx.getImageData(x, 18, 1, 1).data.slice(0, 3)) > 8
    return [(video.videoWidth / video.videoHeight).toFixed(2), lit(3), lit(32), lit(60)].join(' ')
  })
const float = (page, on) => ask(page, ({ player }, open) => player.setPictureInPicture(open), on)
const setStyle = (page, style) =>
  ask(page, ({ player }, look) => player.picture.setStyle(look), style)

// Exercise the Safari handoff with a real system window where automation supports it.
const safariMovie = (page) =>
  ask(page, ({ player }) => {
    const video = HTMLVideoElement.prototype
    Object.defineProperty(video, 'webkitPresentationMode', { value: 'inline', configurable: true })
    video.webkitSupportsPresentationMode = (mode) => mode === 'picture-in-picture'
    video.webkitSetPresentationMode = () => {
      throw new Error('The standard request takes precedence.')
    }
    player.subtitles.select(null)
  })

test('a document that blocks Picture in Picture never switches the movie to another reader', async ({
  page,
}) => {
  await safariMovie(page)
  const result = await ask(page, async ({ player, shadowRoot }) => {
    Object.defineProperty(document, 'pictureInPictureEnabled', { value: false })
    const opening = player.setPictureInPicture(true).catch((error) => error.message)
    const videos = shadowRoot.querySelectorAll('#screen video').length
    return [player.canPictureInPicture, videos, await opening]
  })
  expect(result).toEqual([false, 0, 'Picture in Picture is unavailable.'])
})

test('a refused Picture in Picture exit leaves the window and its buttons working', async ({
  page,
  browserName,
}) => {
  test.skip(await windowless(page, browserName), 'This browser has no floating window.')
  for (const browser of [true, false]) {
    await ask(
      page,
      ({ player }, native) => (native ? player.output.useBrowser() : player.output.useManaged()),
      browser,
    )
    await toggle(page)
    await float(page, true)
    const result = await ask(page, async ({ player, shadowRoot }) => {
      document.exitPictureInPicture = async () => {
        throw new DOMException('Denied', 'NotAllowedError')
      }
      try {
        const name = await player.setPictureInPicture(false).catch((error) => error.name)
        shadowRoot.pictureInPictureElement.pause()
        return [name, player.playback.pictureInPicture]
      } finally {
        delete document.exitPictureInPicture
      }
    })
    expect(result).toEqual(['NotAllowedError', true])
    await expect(page.locator('#state')).toHaveText('paused')
    await float(page, false)
    await expect(page.locator('#away')).toBeHidden()
  }
})

test('WebKit presentation can be unavailable for one video in an enabled document', async ({
  page,
}) => {
  const result = await ask(page, async ({ player }) => {
    await player.output.useBrowser()
    Object.defineProperty(document, 'pictureInPictureEnabled', { value: true })
    const video = part('#screen video')
    video.webkitSupportsPresentationMode = () => false
    let requests = 0
    video.requestPictureInPicture = async () => requests++
    await player.setPictureInPicture(true).catch(() => {})
    return [player.canPictureInPicture, requests]
  })
  expect(result).toEqual([false, 0])
})

test('WebKit presentation changes follow the video even when the browser opens it', async ({
  page,
}) => {
  await ask(page, async ({ player }) => {
    await player.output.useBrowser()
    const video = part('#screen video')
    Object.defineProperty(video, 'webkitPresentationMode', { value: 'inline', writable: true })
    video.disablePictureInPicture = true
    video.webkitSetPresentationMode = (mode) => {
      setTimeout(() => {
        video.webkitPresentationMode = mode
        video.dispatchEvent(new Event('webkitpresentationmodechanged'))
      }, 20)
    }
    video.webkitSetPresentationMode('picture-in-picture')
  })
  await expect(page.locator('#away')).toBeVisible()
  await expect(page.locator('#pip')).toHaveAccessibleName('Exit Picture in Picture')
  await expect(page.locator('#pip')).toBeVisible()
  await float(page, false)
  expect(await page.evaluate(() => part('#screen video').webkitPresentationMode)).toBe('inline')
  await expect(page.locator('#away')).toBeHidden()
  await expect(page.locator('#state')).toHaveText('paused')

  const allowed = await ask(page, ({ player }) => {
    delete Document.prototype.pictureInPictureEnabled
    delete Document.prototype.exitPictureInPicture
    delete HTMLVideoElement.prototype.requestPictureInPicture
    const video = part('#screen video')
    video.disablePictureInPicture = false
    video.webkitSupportsPresentationMode = () => false
    const blocked = player.canPictureInPicture
    video.webkitSupportsPresentationMode = (mode) => mode === 'picture-in-picture'
    return [blocked, player.canPictureInPicture]
  })
  expect(allowed).toEqual([false, true])
  await float(page, true)
  await expect(page.locator('#away')).toBeVisible()
  await page.evaluate(() => part('#screen video').webkitSetPresentationMode('inline'))
  await expect(page.locator('#away')).toBeHidden()
})

test('a finite movie keeps its timeline in Safari Picture in Picture', async ({
  page,
  browserName,
}) => {
  test.skip(await windowless(page, browserName), 'This browser has no floating window.')
  await safariMovie(page)
  for (const local of [false, true]) {
    if (local) {
      await page.locator('#file').setInputFiles('samples/night-signal.mp4')
      await expect(page.locator('#state')).toHaveText('paused')
    }
    await ask(page, ({ player }) => {
      player.setLoop({ start: 0, end: player.duration })
      player.seek(5)
    })
    await expect(page.locator('#state')).toHaveText('paused')
    const during = await ask(page, async ({ player }) => {
      const opening = player.setPictureInPicture(true)
      const time = [player.currentTime, player.duration, player.playback.duration]
      await opening
      return time
    })
    expect(during).toEqual([5, 60, 60])
    const timeline = await ask(page, ({ shadowRoot }) => {
      const video = shadowRoot.pictureInPictureElement
      return [video.duration, video.currentTime, video.paused]
    })
    expect(timeline[0]).toBeCloseTo(60, 0)
    expect(timeline[1]).toBeCloseTo(5, 1)
    expect(timeline[2]).toBe(true)
    await ask(page, ({ player }) => player.seek(14))
    await page.waitForFunction(() => Math.abs(part('video').currentTime - 14) < 0.05)
    await page.evaluate(() => document.exitPictureInPicture())
    await expect(page.locator('#screen video')).toHaveCount(0)
    await expect(page.locator('#state')).toHaveText('paused')
    expect(await ask(page, ({ player }) => player.currentTime)).toBeCloseTo(14, 1)
  }
})

test('cancelling Safari entry leaves the file playing in the tab', async ({
  page,
  browserName,
}) => {
  test.skip(await windowless(page, browserName), 'This browser has no floating window.')
  await safariMovie(page)
  await toggle(page)
  await expect(page.locator('#state')).toHaveText('playing')
  const result = await ask(page, async ({ player }) => {
    const opening = player.setPictureInPicture(true).catch((error) => error.name)
    await player.setPictureInPicture(false)
    return opening
  })
  expect(result).toBe('AbortError')
  await expect(page.locator('#state')).toHaveText('playing')
  await expect(page.locator('#screen video')).toHaveCount(0)
  await float(page, true)
  await expect.poll(() => ask(page, ({ player }) => player.currentTime)).toBeGreaterThan(1)
  await float(page, false)
  await expect(page.locator('#state')).toHaveText('playing')
  await expect(page.locator('#screen video')).toHaveCount(0)
})

test('a refused movie window restores the reader and replacing it never restores the old title', async ({
  page,
  browserName,
}) => {
  test.skip(await windowless(page, browserName), 'This browser has no floating window.')
  await safariMovie(page)
  const denied = await ask(page, async ({ player }) => {
    const video = HTMLVideoElement.prototype
    const enter = video.requestPictureInPicture
    video.requestPictureInPicture = async () => {
      throw new DOMException('Denied', 'NotAllowedError')
    }
    try {
      return await player.setPictureInPicture(true).catch((error) => error.name)
    } finally {
      video.requestPictureInPicture = enter
    }
  })
  expect(denied).toBe('NotAllowedError')
  await expect(page.locator('#screen video')).toHaveCount(0)
  await expect(page.locator('#state')).toHaveText('paused')
  await float(page, true)
  await page.locator('#file').setInputFiles('testdata/Tracks.mkv')
  await expect(page.locator('#name')).toHaveText('Tracks.mkv')
  await expect(page.locator('#state')).toHaveText('paused')
  await expect(page.locator('#screen video')).toHaveCount(0)
  expect(await ask(page, ({ player }) => player.playback.pictureInPicture)).toBe(false)
})

test('a window closed during entry leaves the player in the tab', async ({ page, browserName }) => {
  test.skip(await windowless(page, browserName), 'This browser has no floating window.')
  await toggle(page)
  const state = await ask(page, async ({ player }) => {
    const video = HTMLVideoElement.prototype
    const request = video.requestPictureInPicture
    video.requestPictureInPicture = async function () {
      const result = await request.call(this)
      await document.exitPictureInPicture()
      return result
    }
    try {
      await player.setPictureInPicture(true)
      return player.playback.pictureInPicture
    } finally {
      video.requestPictureInPicture = request
    }
  })
  expect(state).toBe(false)
  await expect(page.locator('#away')).toBeHidden()
  await expect(page.locator('#screen video')).toHaveCount(0)
})

test('the tab brings the picture back, even after several fast returns', async ({
  page,
  browserName,
}) => {
  test.skip(await windowless(page, browserName), 'This browser has no floating window.')
  await toggle(page)
  for (let i = 0; i < 3; i++) {
    await float(page, true)
    const back = page.locator('#away button')
    await expect(back).toHaveAccessibleName('Exit Picture in Picture')
    await back.click()
    await expect(page.locator('#away')).toBeHidden()
    await expect(page.locator('#state')).toHaveText('playing')
  }
  await expect(page.locator('#screen video')).toHaveCount(0)
})

test('a previous floating video cannot pause the next one', async ({ page, browserName }) => {
  test.skip(await windowless(page, browserName), 'This browser has no floating window.')
  await toggle(page)
  await float(page, true)
  const state = await ask(page, async (element) => {
    const { player } = element
    const previous = element.shadowRoot.pictureInPictureElement
    await player.setPictureInPicture(false)
    await player.setPictureInPicture(true)
    previous.pause()
    await new Promise((resolve) => setTimeout(resolve, 50))
    return player.playback.state
  })
  expect(state).toBe('playing')
})

test('opening a paused floating window ignores a browser play command only during entry', async ({
  page,
  browserName,
}) => {
  test.skip(await windowless(page, browserName), 'This browser has no floating window.')
  const paused = await ask(page, async ({ player }) => {
    const session = navigator.mediaSession
    const bind = session.setActionHandler.bind(session)
    const video = HTMLVideoElement.prototype
    const request = video.requestPictureInPicture
    let play
    player.setMediaSession(null)
    session.setActionHandler = (action, handler) => {
      if (action === 'play') play = handler
      bind(action, handler)
    }
    try {
      player.setMediaSession({ title: document.title })
      video.requestPictureInPicture = function () {
        // Dia sends Play before it has presented the window.
        play({ action: 'play' })
        return request.call(this)
      }
      await player.setPictureInPicture(true)
      const pausedAtEntry = !player.playback.playing
      await play({ action: 'play' })
      return pausedAtEntry
    } finally {
      video.requestPictureInPicture = request
      delete session.setActionHandler
    }
  })
  expect(paused).toBe(true)
  await expect(page.locator('#state')).toHaveText('playing')
})

test('closing the floating window can pause a movie just resumed after a seek', async ({
  page,
  browserName,
}) => {
  test.skip(await windowless(page, browserName), 'This browser has no floating window.')
  await float(page, true)
  await page.waitForFunction(() => part('video').paused)
  await ask(page, async ({ player, shadowRoot }) => {
    const video = shadowRoot.pictureInPictureElement
    // A paused seek briefly plays the video to show the new frame.
    const frame = new Promise((resolve) => video.addEventListener('play', resolve, { once: true }))
    player.seek(5)
    await frame
    await player.play()
    video.pause()
    await document.exitPictureInPicture()
  })
  await expect(page.locator('#away')).toBeHidden()
  await expect(page.locator('#state')).toHaveText('paused')
})

test('a paused return in the active tab needs no focus change', async ({ page, browserName }) => {
  test.skip(await windowless(page, browserName), 'This browser has no floating window.')
  for (const browser of [false, true]) {
    if (browser) await ask(page, ({ player }) => player.output.useBrowser())
    await float(page, true)
    await ask(page, async ({ shadowRoot }) => {
      const video = shadowRoot.pictureInPictureElement
      video.addEventListener('leavepictureinpicture', (event) => event.stopImmediatePropagation(), {
        capture: true,
      })
      // Let the paused player go idle before the window disappears.
      await new Promise((resolve) => setTimeout(resolve, 500))
      await document.exitPictureInPicture()
    })
    await expect(page.locator('#away')).toBeHidden()
    await expect(page.locator('#state')).toHaveText('paused')
  }
})

test('a second language stays above the first in the floating window', async ({
  page,
  browserName,
}) => {
  test.skip(await windowless(page, browserName), 'This browser has no floating window.')
  await float(page, true)
  await ask(page, ({ player }) => {
    const { subtitles } = player
    window.lines = {}
    const draw = CanvasRenderingContext2D.prototype.fillText
    CanvasRenderingContext2D.prototype.fillText = function (text, x, y, ...rest) {
      if (text === 'One' || text === 'Eins')
        window.lines[text] = { y, width: this.measureText('M').width }
      draw.call(this, text, x, y, ...rest)
    }
    subtitles.select(null)
    subtitles.load('WEBVTT\n\n00:00.000 --> 00:59.000\nOne')
    subtitles.loadSecond('WEBVTT\n\n00:00.000 --> 00:59.000\nEins')
  })
  await expect.poll(() => page.evaluate(() => Object.keys(window.lines).length)).toBe(2)
  const { One, Eins } = await page.evaluate(() => window.lines)
  expect(Eins.y).toBeLessThan(One.y)
  expect(Eins.width).toBeLessThan(One.width)
})

test('a paused floating window shows and clears disc subtitles', async ({ page, browserName }) => {
  test.skip(await windowless(page, browserName), 'This browser has no floating window.')
  await float(page, true)
  const white = () =>
    ask(page, (element) => {
      const video = element.shadowRoot.pictureInPictureElement
      const ctx = document.createElement('canvas').getContext('2d')
      ctx.drawImage(video, 0, 0, 160, 90)
      return Math.min(...ctx.getImageData(72, 76, 1, 1).data.slice(0, 3)) > 230
    })
  await expect.poll(white).toBe(false)
  await ask(
    page,
    ({ player }, data) => {
      player.subtitles.select(null)
      player.subtitles.load(Uint8Array.from(data))
    },
    [...displaySet(0, true)],
  )
  await expect.poll(white).toBe(true)
  await ask(page, ({ player }) => player.subtitles.setDelay(3))
  await expect.poll(white).toBe(false)
  await ask(page, ({ player }) => player.subtitles.setDelay(0))
  await expect.poll(white).toBe(true)
  await ask(page, ({ player }) => player.subtitles.load(null))
  await expect.poll(white).toBe(false)
  await expect(page.locator('#state')).toHaveText('paused')
})

test('a return without a leave event releases the floating video', async ({
  page,
  browserName,
}) => {
  test.skip(await windowless(page, browserName), 'This browser has no floating window.')
  for (const state of ['playing', 'paused']) {
    await toggle(page)
    await expect(page.locator('#state')).toHaveText(state)
    await float(page, true)
    await ask(
      page,
      async (element, paused) => {
        const video = element.shadowRoot.pictureInPictureElement
        video.addEventListener(
          'leavepictureinpicture',
          (event) => event.stopImmediatePropagation(),
          {
            capture: true,
          },
        )
        if (paused) await new Promise((resolve) => setTimeout(resolve, 500))
        await document.exitPictureInPicture()
        if (paused) window.dispatchEvent(new Event('focus'))
      },
      state === 'paused',
    )
    await expect(page.locator('#away')).toBeHidden()
    await expect(page.locator('#screen video')).toHaveCount(0)
    await expect(page.locator('#state')).toHaveText(state)
  }
})

test('the floating window takes each new shape', async ({ page, browserName }) => {
  test.skip(await windowless(page, browserName), 'This browser has no floating window.')
  await toggle(page)
  await page.locator('#pip').click()
  await expect.poll(() => inWindow(page)).toBe('1.78 true true true')
  await setStyle(page, { aspectRatio: 1 })
  await expect.poll(() => inWindow(page)).toBe('1.00 true true true')
  await setStyle(page, { rotation: 90 })
  await expect.poll(() => inWindow(page)).toBe('0.56 true true true')
})

test('the button of the floating window knows at once that it closed', async ({
  page,
  browserName,
}) => {
  test.skip(await windowless(page, browserName), 'This browser has no floating window.')
  await toggle(page)
  await page.locator('#pip').click()
  await expect.poll(() => inWindow(page)).toBe('1.78 true true true')
  // The clock of the player looks four times a second, and this must not wait for it.
  const open = await ask(page, async ({ player }) => {
    const heard = []
    const stop = player.subscribe((now) => heard.push(now.pictureInPicture), { interval: 60_000 })
    await player.setPictureInPicture(false)
    await new Promise((resolve) => setTimeout(resolve, 150))
    stop()
    return heard.at(-1)
  })
  expect(open).toBe(false)
})

test('in Safari the floating window keeps its first shape, and others get bars', async ({
  page,
  browserName,
}, testInfo) => {
  test.skip(await windowless(page, browserName), 'This browser has no floating window.')
  // The window of macOS does not take every new shape, and Safari then cuts the picture off.
  // Take what tells the browsers apart from Safari.
  await page.addInitScript(() => {
    delete window.MediaStreamTrackGenerator
    HTMLVideoElement.prototype.webkitSetPresentationMode = () => {}
  })
  await page.reload()
  await page.locator('#stats').click()
  await toggle(page)
  await expect(page.locator('#state')).toHaveText('playing')
  await page.locator('#pip').click()
  await expect.poll(() => inWindow(page)).toBe('1.78 true true true')
  await setStyle(page, { aspectRatio: 1 })
  await expect.poll(() => inWindow(page)).toBe('1.78 false true false')
  await setStyle(page, {})
  await expect.poll(() => inWindow(page)).toBe('1.78 true true true')

  // The first shape is the one that the viewer chose before.
  await float(page, false)
  await setStyle(page, { rotation: 90 })
  await page.locator('#pip').click()
  await expect.poll(() => inWindow(page)).toBe('0.56 true true true')

  // A new title has its own, also if the window opens before its first picture.
  await setStyle(page, {})
  const square = testInfo.outputPath('square.mp4')
  encode([...movie, '-t', '4', '-vf', 'scale=360:360', square])
  await page.route('**/square.mp4', (route) => route.fulfill({ path: square }))
  await page.locator('#stage').click()
  await ask(page, async ({ player }) => {
    const opening = player.open(new URL('/square.mp4', location.href))
    while (!player.canPictureInPicture) await new Promise((resolve) => setTimeout(resolve))
    await player.setPictureInPicture(true)
    await opening
  })
  await expect.poll(() => inWindow(page)).toBe('1.00 true true true')
})

test('audio-only playback supports seek, replay and replacement without a video surface', async ({
  page,
}, testInfo) => {
  const song = testInfo.outputPath('audio.m4a')
  execFileSync('ffmpeg', [
    '-v',
    'error',
    '-i',
    'samples/night-signal.mp4',
    '-t',
    '6',
    '-map',
    '0:a:0',
    '-map_chapters',
    '-1',
    '-c:a',
    'copy',
    '-y',
    song,
  ])
  await page.locator('#file').setInputFiles(song)
  await expect(page.locator('#audio-stage')).toBeVisible()
  await expect(page.locator('#state')).toHaveText('paused')
  await expect(page.locator('#frames')).toHaveText('0')
  await expect(page.locator('#pip')).toBeHidden()
  await toggle(page)
  await expect.poll(() => peak(page)).toBeGreaterThan(0.01)
  await page.locator('#seek').press('End')
  await expect(page.locator('#state')).toHaveText('ended')
  await toggle(page)
  await expect.poll(() => peak(page)).toBeGreaterThan(0.01)
  await page.locator('#sample').click()
  await expect(page.locator('#audio-stage')).toBeHidden()
  await expect(page.locator('#pip')).toBeVisible()
  await expect(page.locator('#state')).toHaveText('paused')
  await expect(page.locator('#screen canvas')).toHaveCount(1)
})

test('AV1 falls back to WASM without browser video decoding and seeks', async ({
  page,
}, testInfo) => {
  const film = testInfo.outputPath('av1.mp4')
  execFileSync('ffmpeg', [
    '-v',
    'error',
    '-i',
    'samples/night-signal.mp4',
    '-t',
    '4',
    '-map',
    '0:v:0',
    '-map_chapters',
    '-1',
    '-vf',
    'scale=320:180',
    '-c:v',
    'libsvtav1',
    '-preset',
    '12',
    '-g',
    '24',
    '-threads',
    '2',
    '-y',
    film,
  ])
  await page.evaluate(() => Object.defineProperty(window, 'VideoDecoder', { value: undefined }))
  await page.locator('#file').setInputFiles(film)
  await expect(page.locator('#decoder')).toHaveText('FFmpeg · WASM')
  await expect(page.locator('#state')).toHaveText('paused')
  const first = await picture(page)
  await page.locator('#seek').evaluate((slider) => {
    slider.value = '2.5'
    slider.dispatchEvent(new Event('change'))
  })
  await expect.poll(() => picture(page)).not.toBe(first)
  await toggle(page)
  await expect
    .poll(async () => Number(await page.locator('#frames').textContent()))
    .toBeGreaterThan(10)
})

for (const software of [false, true]) {
  test(
    'variable MP4 presents the final composition timestamp after forward and reverse seeks' +
      (software ? ' with software decoding' : ''),
    async ({ page }) => {
      await page.evaluate(() => {
        const draw = CanvasRenderingContext2D.prototype.drawImage
        CanvasRenderingContext2D.prototype.drawImage = function (frame, ...args) {
          const result = draw.call(this, frame, ...args)
          if (frame instanceof VideoFrame) window.lastPTS = frame.timestamp
          return result
        }
      })
      if (software) await page.locator('#decode-mode').selectOption('software')
      await page.locator('#file').setInputFiles('testdata/Variable.mp4')
      const slider = page.locator('#seek')
      await expect(slider).toHaveAttribute('max', '0.96')
      await expect(page.locator('#state')).toHaveText('paused')
      if (software) await expect(page.locator('#decoder')).toHaveText('FFmpeg · WASM')
      for (const target of [0.92, 0.16, 0.92]) {
        await slider.evaluate((input, seconds) => {
          window.lastPTS = null
          input.valueAsNumber = seconds
          input.dispatchEvent(new Event('input'))
          input.dispatchEvent(new Event('change'))
        }, target)
        await expect.poll(() => page.evaluate(() => window.lastPTS)).toBe(Math.round(target * 1e6))
        await expect(page.locator('#state')).toHaveText('paused')
      }
    },
  )
}

test('browser MP4 switches preserve a paused seek, playback and timeline controls', async ({
  page,
}) => {
  const mode = page.locator('#decode-mode')
  const browser = mode.locator('option[value=browser]')
  await expect(browser).toBeDisabled()
  await page.locator('#file').setInputFiles('samples/night-signal.mp4')
  await expect(browser).toBeEnabled()
  await expect(page.locator('#state')).toHaveText('paused')
  const seek = page.locator('#seek')
  await seek.evaluate((input) => {
    input.value = '3.25'
    input.dispatchEvent(new Event('change'))
  })
  await expect(page.locator('#state')).toHaveText('paused')
  await mode.selectOption('browser')
  await expect(page.locator('#engine')).toHaveText('Browser MP4')
  await expect(page.locator('#state')).toHaveText('paused')
  await page.waitForFunction(() => {
    const video = part('video')
    return video?.paused && !video.seeking && Math.abs(video.currentTime - 3.25) < 0.05
  })
  await expect.poll(() => loaded(page)).toContain('gradient')
  await page.locator('#mute').click()
  await toggle(page)
  await page.waitForFunction(() => part('video').currentTime > 3.7)
  await mode.selectOption('software')
  await expect(page.locator('#decoder')).toHaveText('FFmpeg · WASM')
  await expect(page.locator('#state')).toHaveText('playing')
  await expect(page.locator('#screen video')).toHaveCount(0)
  await expect.poll(() => seek.evaluate((input) => input.valueAsNumber)).toBeGreaterThan(3.7)
  await toggle(page)
  await expect(page.locator('#state')).toHaveText('paused')
  await page.locator('#sample').click()
  await expect(browser).toBeDisabled()
})
