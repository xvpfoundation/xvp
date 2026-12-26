import assert from 'node:assert/strict'

// Compare actual canvas submissions with the first scheduled PCM block on
// the same Web Audio clock. No simulation of a physical sink or speakers.
export async function checkLatency(page, base) {
  await page.evaluate(async (url) => {
    const p = window.player
    const clip = (window.calibrationClip = new File(
      [await (await fetch(url)).blob()],
      'calibration.mp4',
    ))
    const schedule = AudioBufferSourceNode.prototype.start
    const draw = CanvasRenderingContext2D.prototype.drawImage
    AudioBufferSourceNode.prototype.start = function (...args) {
      const result = schedule.apply(this, args)
      if (!window.clock) window.clock = { ctx: this.context, anchor: args[0] - (args[1] ?? 0) }
      return result
    }
    CanvasRenderingContext2D.prototype.drawImage = function (source, ...args) {
      const result = draw.call(this, source, ...args)
      if (window.clock && source instanceof VideoFrame && this.canvas.isConnected) {
        const { ctx, anchor } = window.clock
        window.measurements.push([
          source.timestamp,
          (ctx.currentTime - anchor) * 1000 - source.timestamp / 1000,
          performance.now(),
        ])
      }
      return result
    }
    p.volume = 0
    await p.open(clip, { protocol: 'file' })
    for (const delay of [NaN, -0.01, 0.401, Infinity]) {
      let refused = false
      try {
        p.sound.setLatency(delay)
      } catch (e) {
        refused = e instanceof RangeError
      }
      if (!refused) throw Error('Invalid latency accepted')
    }
  }, base + '/stamped-raw.mp4')
  const runs = []
  for (const ms of [0, 120]) {
    await page.evaluate((delay) => {
      window.clock = undefined
      window.measurements = []
      const p = window.player
      p.sound.setLatency(delay)
      p.seek(0)
    }, ms / 1000)
    await page.waitForFunction(() => window.player.playback.state === 'paused', null, {
      timeout: 5000,
    })
    await page.click('#play')
    await page.waitForFunction(() => window.player.playback.currentTime > 1.8, null, {
      timeout: 6000,
    })
    runs.push(
      await page.evaluate(async (delay) => {
        const p = window.player
        const before = p.playback.dropped
        p.pause()
        if (p.playback.calibratedLatency !== delay || p.playback.dropped)
          throw Error(
            'Lost calibration or pictures ' +
              JSON.stringify({
                delay,
                actual: p.playback.calibratedLatency,
                before,
                after: p.playback.dropped,
                decoder: p.playback.decoder,
                frames: window.measurements.length,
                gaps: window.measurements
                  .flatMap(([us, offset, wall], i, rows) => {
                    if (!i) return []
                    const [prev, priorOffset, at] = rows[i - 1]
                    if (us - prev < 50000 && wall - at < 70) return []
                    return [{ prev, us, offset, priorOffset, wallMs: wall - at }]
                  })
                  .slice(0, 8),
                first: window.measurements.slice(0, 3),
                last: window.measurements.slice(-6),
              }),
          )
        const frozen = p.playback.currentTime
        // Allow already submitted audio to drain. The playhead must stay
        // frozen, and every intervening picture must reach the canvas.
        await new Promise((resolve) => setTimeout(resolve, 1000 * delay + 120))
        const last = window.measurements.at(-1)[0] / 1e6
        if (
          p.playback.state !== 'paused' ||
          p.playback.currentTime !== frozen ||
          p.playback.dropped ||
          last > frozen + 0.001 ||
          frozen - last > 0.042
        )
          throw Error(
            'Incorrect paused picture ' +
              JSON.stringify({ frozen, last, dropped: p.playback.dropped }),
          )
        return window.measurements.filter(([us]) => us >= 500000 && us < 1500000)
      }, ms / 1000),
    )
  }
  const first = new Map(runs[0])
  const changes = runs[1].map(([us, ms]) => ms - first.get(us)).sort((a, b) => a - b)
  assert.ok(
    first.size >= 24 && changes.length === first.size && changes.every(Number.isFinite),
    'Missing paired video timestamps',
  )
  const median = changes[Math.floor(changes.length / 2)]
  assert.ok(Math.abs(median - 120) <= 25, 'Expected 120 ms shift ' + JSON.stringify(changes))
  await page.evaluate(() => {
    window.measurements = []
    window.player.seek(5)
  })
  await page.waitForFunction(() => window.player.playback.state === 'paused', null, {
    timeout: 5000,
  })
  await page.click('#play')
  await page.waitForFunction(() => window.player.playback.state === 'ended', null, {
    timeout: 5000,
  })
  const tail = await page.evaluate(() => window.measurements.map(([us]) => us))
  assert.deepEqual(
    tail,
    Array.from({ length: 24 }, (_, i) => 5000000 + Math.round((i * 1000) / 24) * 1000),
  )
  await page.evaluate(async () => {
    const p = window.player
    window.clock.ctx.dispatchEvent(new Event('sinkchange'))
    if (p.playback.calibratedLatency !== undefined) throw Error('Old sink calibration retained')
    p.sound.setLatency(0.4)
    p.sound.setLatency(null)
    if (p.playback.calibratedLatency !== undefined) throw Error('Reset failed')
    p.sound.setLatency(0.12)
    await p.open(window.calibrationClip, { protocol: 'file' })
    if (p.playback.calibratedLatency !== undefined)
      throw Error('Calibration crossed source boundary')
  })
  console.log(
    'Passed route calibration,',
    changes.length,
    'paired frames, median shift',
    median.toFixed(2),
    'ms, pause, final 24 frames, sink event and source reset',
  )
}
