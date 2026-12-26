import { installMeters } from './tone-probe.js'
import { execFileSync } from 'node:child_process'
import assert from 'node:assert/strict'

export function radioSuite(media) {
  const audio = execFileSync('ffmpeg', [
    '-v',
    'error',
    '-f',
    'lavfi',
    '-i',
    'sine=frequency=750:duration=12:sample_rate=48000',
    '-c:a',
    'libmp3lame',
    '-b:a',
    '128k',
    '-write_xing',
    '0',
    '-id3v2_version',
    '0',
    '-f',
    'mp3',
    '-',
  ])
  let requests = 0
  let closes = 0
  const stalls = []
  const reads = []
  for (const kind of ['icy', 'ts-wasm']) {
    media.routes.set('/radio-body-' + kind, (_, res) => {
      const start = performance.now()
      const timer = setTimeout(() => res.end(), 2200)
      res.once('close', () => {
        clearTimeout(timer)
        reads.push([kind, Math.round(performance.now() - start)])
      })
      if (kind === 'icy') {
        res.writeHead(200, {
          'content-type': 'audio/mpeg',
          'icy-metaint': '8192',
          'access-control-expose-headers': 'icy-metaint',
        })
        res.write(audio.subarray(0, 128))
      } else {
        res.writeHead(200, { 'content-type': 'video/mp2t' })
        res.write(Buffer.of(0x47))
      }
    })
  }
  media.routes.set('/radio-stall', (_, res) => {
    const start = performance.now()
    const timer = setTimeout(() => res.writeHead(403).end(), 1500)
    res.once('close', () => {
      clearTimeout(timer)
      stalls.push(performance.now() - start)
    })
  })
  media.routes.set('/radio-invalid', (_, res) =>
    res
      .writeHead(200, {
        'Content-Type': 'audio/mpeg',
        'icy-metaint': '0',
        'access-control-expose-headers': 'icy-metaint',
      })
      .end(audio),
  )
  media.routes.set('/radio-mp3', (req, res) => {
    requests++
    res.once('close', () => closes++)
    if (req.headers['icy-metadata'] !== '1') return res.writeHead(400).end()
    res.writeHead(200, {
      'content-type': 'audio/mpeg',
      'icy-metaint': '8192',
      'access-control-expose-headers': 'icy-metaint',
    })
    for (let i = 0; i < 20; i++) {
      res.write(audio.subarray(i * 8192, (i + 1) * 8192))
      const title = ['صوت', 'Signal <b>two</b>', null, ''][i]
      const text =
        title == null
          ? Buffer.alloc(0)
          : Buffer.from("StreamTitle='" + title + "';StreamUrl='https://invalid.invalid/';")
      const n = Math.ceil(text.length / 16)
      const block = Buffer.alloc(n * 16)
      text.copy(block)
      res.write(Buffer.of(n))
      if (n) {
        res.write(block.subarray(0, 3))
        res.write(block.subarray(3))
      }
    }
    // Leave the connection open. Replacement must cancel the unread tail.
  })
  return async (page) => {
    await page.evaluate(installMeters)
    const before = requests
    const stalled = stalls.length
    const reading = reads.length
    const supported = await page.evaluate(async (base) => {
      const p = window.player
      p.volume = 0
      const expectError = async (path, message) => {
        let failure
        try {
          await p.open(base + path, { protocol: 'icy' })
        } catch (error) {
          failure = error.message
        }
        if (failure !== message || p.playback.retries)
          throw Error('Incorrect radio refusal ' + failure)
      }
      if (!window.AudioDecoder) {
        await expectError('/radio-mp3', 'MP3 radio requires WebCodecs audio.')
        return false
      }
      await expectError('/radio-invalid', 'Expected MP3 with a visible ICY metadata interval.')
      const options = { requests: { timeoutMs: 200 } }
      const begin = performance.now()
      const rejected = await p.open(base + '/radio-stall', { protocol: 'icy', ...options }).then(
        () => false,
        () => true,
      )
      const elapsed = performance.now() - begin
      if (!rejected || elapsed < 180 || elapsed > 1200 || p.playback.retries)
        throw Error('Wrong radio handshake deadline ' + elapsed)
      for (const broadcastReadTimeoutMs of [0, -1, 3.5, 60001, NaN]) {
        const refused = await p
          .open(base + '/radio-mp3', { protocol: 'icy', requests: { broadcastReadTimeoutMs } })
          .then(
            () => false,
            (e) => e.name === 'RangeError',
          )
        if (!refused) throw Error('Invalid read deadline accepted')
      }
      for (const kind of ['icy', 'ts-wasm']) {
        const start = performance.now()
        const refused = await p
          .open(base + '/radio-body-' + kind, {
            protocol: kind,
            requests: { timeoutMs: 4000, broadcastReadTimeoutMs: 250 },
          })
          .then(
            () => false,
            () => true,
          )
        const delay = performance.now() - start
        if (!refused || delay < 230 || delay > 2000 || p.playback.retries)
          throw Error('Wrong ' + kind + ' body deadline ' + delay)
      }
      options.requests.broadcastReadTimeoutMs = 250
      await p.open(base + '/radio-mp3', { protocol: 'icy', ...options })
      return true
    }, media.url)
    if (!supported) {
      assert.equal(requests, before)
      console.log('Passed radio refusal before fetch. Skipped MP3 playback without WebCodecs audio')
      return
    }
    await page.evaluate(() => {
      const p = window.player
      const { audioOnly, live, retries, state } = p.playback
      if (!audioOnly || !live || retries || state !== 'paused' || p.canPictureInPicture)
        throw Error('Invalid radio state')
      p.volume = 1
      if (!p.buffered.length) throw Error('Empty radio buffer')
    })
    await page.click('#play')
    await page.waitForFunction(() => window.player.playback.currentTime > 1.1, null, {
      timeout: 4000,
    })
    await page.evaluate(() => window.signal('radio', [0, 0.475], [0, 0.475]))
    assert.equal(stalls.length, stalled + 1)
    assert.ok(stalls[stalled] < 1200)
    assert.deepEqual(
      reads.slice(reading).map(([kind]) => kind),
      ['icy', 'ts-wasm'],
    )
    assert.ok(
      reads.slice(reading).every(([, ms]) => ms >= 200 && ms < 1500),
      JSON.stringify(reads),
    )
    console.log('Passed idle body deadlines', reads.slice(reading))
    assert.equal(closes, before)
    assert.equal(await page.evaluate(() => window.player.playback.retries), 0)
    console.log(
      'Passed radio handshake cancellation and longer body',
      Math.round(stalls[stalled]),
      'ms',
    )
    await page.waitForFunction(() => window.player.metadataBetween(0, 6).length >= 3, null, {
      timeout: 5000,
    })
    const stamps = await page.evaluate(() => {
      const p = window.player
      return p.metadataBetween(0, 15).map((e) => [e.scheme, e.title, e.start])
    })
    assert.deepEqual(
      stamps.map(([scheme, title]) => [scheme, title]),
      [
        ['icy', 'صوت'],
        ['icy', 'Signal <b>two</b>'],
        ['icy', ''],
      ],
    )
    for (const [i, t] of [0.512, 1.024, 2.048].entries())
      assert.ok(Math.abs(stamps[i][2] - t) < 0.05, JSON.stringify(stamps))
    await page.evaluate(async (base) => {
      const p = window.player
      p.pause()
      p.volume = 0
      await p.open(base + '/vod.mpd', { protocol: 'dash' })
      if (p.metadataBetween(0, 10).length || p.playback.audioOnly) throw Error('Radio state leaked')
    }, media.url)
    for (let i = 0; closes < requests && i < 100; i++) await new Promise((r) => setTimeout(r, 20))
    assert.equal(requests, before + 1)
    assert.equal(closes, requests)
    console.log(
      'Passed MP3 radio, 750 Hz audio, timed ICY titles, empty update and cancellation',
      stamps.map((e) => e[2]),
    )
  }
}
