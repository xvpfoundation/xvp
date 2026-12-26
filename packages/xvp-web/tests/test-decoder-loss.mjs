// Interrupt active browser decoders rather than rejecting configuration.
// Keep the original media, worker and presentation queues in the test.
export async function checkDecoderLoss(page, base) {
  await page.evaluate(async (url) => {
    const p = window.player
    p.volume = 0
    const active = {}
    for (const [kind, Decoder] of [
      ['video', window.VideoDecoder],
      ['audio', window.AudioDecoder],
    ]) {
      if (!Decoder) continue
      const decode = Decoder.prototype.decode
      Decoder.prototype.decode = function (chunk) {
        active[kind] = this
        return decode.call(this, chunk)
      }
    }
    const start = AudioBufferSourceNode.prototype.start
    window.blocks = 0
    AudioBufferSourceNode.prototype.start = function (...args) {
      if (this.buffer?.getChannelData(0).some((sample) => Math.abs(sample) > 0.001)) window.blocks++
      return start.apply(this, args)
    }
    window.interrupt = (kind) => {
      const decoder = active[kind]
      if (!decoder || decoder.state !== 'configured') return false
      decoder.close()
      return true
    }
    const canvas = new OffscreenCanvas(100, 50).getContext('2d', { willReadFrequently: true })
    window.stamp = () => {
      canvas.drawImage(document.querySelector('canvas'), 0, 0, 100, 50)
      const pixels = canvas.getImageData(0, 0, 100, 50).data
      let bits = 0
      for (let i = 0; i < 5; i++) if (pixels[4 * (202 + 5 * i)] > 128) bits |= 1 << i
      return bits / 4
    }
    // Fail the worker that receives the next software video job, whether it
    // is new or was prepared earlier. Terminating it instead would send no
    // error event and exercise the 20 s watchdog.
    window.breakReader = false
    window.faults = 0
    const send = Worker.prototype.postMessage
    Worker.prototype.postMessage = function (message, ...args) {
      if (!window.breakReader || message?.track !== 'video' || !message.software)
        return send.call(this, message, ...args)
      window.breakReader = false
      window.faults++
      setTimeout(() =>
        this.dispatchEvent(
          new ErrorEvent('error', { message: 'Injected codec failure', cancelable: true }),
        ),
      )
    }
    await p.open(url, { protocol: 'file' })
  }, base + '/stamped-raw.mp4')
  await page.click('#play')
  const moving = (t) =>
    page.waitForFunction(
      (time) => {
        const s = window.player.playback
        return s.state === 'playing' && s.currentTime > time
      },
      t,
      { timeout: 6000 },
    )
  await moving(0.35)
  for (const kind of ['video', 'audio']) {
    const trial = await page.evaluate((k) => {
      const s = window.player.playback
      return { decoder: s.decoder, time: s.currentTime, interrupted: window.interrupt(k) }
    }, kind)
    if (!trial.interrupted) {
      console.log('Skipped inactive browser decoder', kind, trial.decoder)
      continue
    }
    await page.waitForFunction(
      ({ decoder, time }) => {
        const s = window.player.playback
        return s.decoder !== decoder && s.state === 'playing' && s.currentTime > time + 0.2
      },
      trial,
      { timeout: 5000 },
    )
    const after = await page.evaluate(() => {
      window.blocks = 0
      const s = window.player.playback
      return { time: s.currentTime, decoder: s.decoder }
    })
    if (!after.decoder.includes('WASM') || after.time > trial.time + 0.8)
      throw Error('Decoder recovery jumped ' + JSON.stringify([trial, after]))
    await moving(after.time + 0.35)
    await page.evaluate(() => {
      const s = window.player.playback
      const delta = s.currentTime - window.stamp()
      if (s.retries !== 0 || !window.blocks || delta < -0.05 || delta > 0.3)
        throw Error(
          'Interrupted output ' + [s.decoder, s.currentTime, delta, window.blocks, s.retries],
        )
    })
    console.log('Passed active decoder closure', kind, trial.decoder, after.decoder)
  }
  await page.evaluate(() => {
    const p = window.player
    p.pause()
    window.breakReader = true
    p.seek(3.375)
  })
  await page.waitForFunction(
    () => {
      const s = window.player.playback
      return (
        s.state === 'paused' &&
        Math.abs(s.currentTime - 3.375) < 0.001 &&
        window.stamp() === 3.25 &&
        window.faults === 1
      )
    },
    null,
    { timeout: 5000 },
  )
  await page.evaluate(() => {
    window.blocks = 0
  })
  await page.click('#play')
  await moving(3.85)
  await page.evaluate(() => {
    if (!window.blocks || window.stamp() < 3.75) throw Error('Missing output after reader recovery')
    window.breakReader = true
    window.player.seek(1.375)
  })
  await page.waitForFunction(() => window.player.playback.state === 'error', null, {
    timeout: 5000,
  })
  await page.evaluate(async (url) => {
    const p = window.player
    if (window.faults !== 2 || !/worker/i.test(p.playback.message))
      throw Error('Wrong fatal error ' + p.playback.message)
    await p.open(url, { protocol: 'file' })
    if (p.playback.state !== 'paused' || window.stamp() !== 0)
      throw Error('Stale failure on replacement')
    const report = await p.shutdown()
    if (report.forcedWorkers) throw Error('Worker cleanup failed')
  }, base + '/stamped-raw.mp4')
  console.log('Passed worker error, paused stamp, PCM, retry exhaustion, replacement and teardown')
}

// A process that disappears without a final event cannot be distinguished
// from a slow read until the worker watchdog expires. Exercise real timers.
export async function checkSilentReader(page, base) {
  await page.evaluate(async (url) => {
    const p = window.player
    p.volume = 0
    await p.open(url, { protocol: 'file', software: true })
    const post = Worker.prototype.postMessage
    window.attempts = []
    Worker.prototype.postMessage = function (message, ...args) {
      post.call(this, message, ...args)
      if (message?.track !== 'video') return
      window.attempts.push([performance.now(), message.start])
      if (window.attempts.length === 1) this.terminate()
    }
    p.seek(3.375)
  }, base + '/stamped-raw.mp4')
  await page.waitForFunction(() => window.attempts.length === 1, null, { timeout: 1500 })
  await page.waitForFunction(
    () => window.player.playback.state === 'paused' && window.attempts.length >= 2,
    null,
    { timeout: 25000 },
  )
  const elapsed = await page.evaluate(() => {
    const p = window.player
    const s = p.playback
    const attempts = window.attempts
    const ms = attempts[1][0] - attempts[0][0]
    const canvas = new OffscreenCanvas(100, 50).getContext('2d')
    canvas.drawImage(document.querySelector('canvas'), 0, 0, 100, 50)
    const pixels = canvas.getImageData(0, 0, 100, 50).data
    let bits = 0
    for (let i = 0; i < 5; i++) if (pixels[4 * (202 + 5 * i)] > 128) bits |= 1 << i
    if (
      ms < 19990 ||
      ms > 21000 ||
      attempts.length !== 2 ||
      attempts.some(([, start]) => Math.abs(start - 3.375) > 0.001) ||
      bits !== 13 ||
      Math.abs(s.currentTime - 3.375) > 0.001 ||
      s.retries
    )
      throw Error('Watchdog failed ' + JSON.stringify([attempts, bits, s.currentTime, s.retries]))
    return ms
  })
  await page.click('#play')
  await page.waitForFunction(() => window.player.playback.currentTime > 3.9, null, {
    timeout: 3500,
  })
  await page.evaluate(() => window.player.shutdown())
  console.log('Passed silent reader termination with one restart after', Math.round(elapsed), 'ms')
}
