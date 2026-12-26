import assert from 'node:assert/strict'
import { installMeters } from './tone-probe.js'

export async function checkExternalAudio(page, base) {
  await page.evaluate(installMeters)
  const wait = (time, state = 'paused') =>
    page.waitForFunction(
      ([t, phase]) => {
        const s = window.player.playback
        return (
          s.state === phase &&
          (phase === 'paused' ? Math.abs(s.currentTime - t) < 0.001 : s.currentTime >= t)
        )
      },
      [time, state],
      { timeout: 5000 },
    )
  const title = base + '/stamped-raw.mp4'
  await page.evaluate(async (url) => {
    const p = window.player
    await p.open(url, { protocol: 'file' })
    window.titleDuration = p.playback.duration
    const canvas = document.querySelector('canvas')
    const ctx = new OffscreenCanvas(100, 50).getContext('2d', { willReadFrequently: true })
    window.stamp = () => {
      ctx.drawImage(canvas, 0, 0, 100, 50)
      const data = ctx.getImageData(0, 0, 100, 50).data
      let bits = 0
      for (let i = 0; i < 5; i++) if (data[4 * (202 + 5 * i)] > 128) bits |= 1 << i
      return bits / 4
    }
    const audio = (window.audioFile = window.wave(2, [3, 1.5]))
    await p.sound.setExternal(audio)
    if (!p.playback.externalAudio || p.tracks.list.some((t) => t.selected))
      throw Error('Missing external audio')
    p.seek(1.25)
    p.sound.setDelay(0.125)
    const start = AudioBufferSourceNode.prototype.start
    // Find the actual first nonzero PCM sample scheduled on the right
    // channel and map its Web Audio deadline back to media time.
    AudioBufferSourceNode.prototype.start = function (when, trim = 0, ...rest) {
      const b = this.buffer
      if (window.onset === undefined && b?.numberOfChannels === 2) {
        const first = b
          .getChannelData(1)
          .findIndex((v, i) => i >= trim * b.sampleRate && Math.abs(v) > 0.001)
        if (first >= 0) {
          const deadline = when + first / b.sampleRate - trim
          // The renderer still borrows the transport during start().
          // Read the two clocks together after the refresh returns.
          AudioBufferSourceNode.prototype.start = start
          queueMicrotask(() => {
            window.onset = p.playback.currentTime + deadline - this.context.currentTime
          })
        }
      }
      return start.call(this, when, trim, ...rest)
    }
  }, title)
  await wait(1.25)
  assert.equal(await page.evaluate(() => window.stamp()), 1.25)
  await page.click('#play')
  await wait(1.7, 'playing')
  const onset = await page.evaluate(async () => {
    await window.signal('external right', [0, 0], [0, 1])
    const p = window.player
    p.pause()
    if (Math.abs(window.stamp() - p.playback.currentTime) > 0.3)
      throw Error('Stale video after pause')
    p.sound.setDelay(0)
    p.seek(3.38)
    return window.onset
  })
  assert.ok(Math.abs(onset - 1.625) < 0.025, 'External tone at ' + onset)
  await wait(3.38)
  assert.equal(await page.evaluate(() => window.stamp()), 3.25)
  await page.click('#play')
  await wait(3.5, 'playing')
  await page.evaluate(async () => {
    const p = window.player
    await window.signal('external both', [1, 0], [0, 1])
    const before = [p.playback.state, p.playback.currentTime, p.playback.externalAudio]
    const start = performance.now()
    let rejected = false
    try {
      await p.sound.setExternal(new Uint8Array([0, 1, 2]))
    } catch {
      rejected = true
    }
    const { state, currentTime, externalAudio, externalAudioLost, dropped } = p.playback
    const observed = JSON.stringify({
      before,
      rejected,
      state,
      currentTime,
      externalAudio,
      externalAudioLost,
      dropped,
      ms: performance.now() - start,
    })
    console.log('Invalid soundtrack', observed)
    if (!rejected || !externalAudio || state !== 'playing')
      throw Error('Bad source disturbed playback ' + observed)
    const at = p.playback.currentTime
    await p.sound.setExternal(null)
    if (
      p.playback.externalAudio ||
      p.playback.currentTime + 0.001 < at ||
      !p.tracks.list.some((t) => t.selected)
    )
      throw Error('Original track missing')
  })
  await wait(4, 'playing')
  await page.evaluate(async () => {
    const p = window.player
    p.pause()
    const bytes = new Uint8Array(await window.audioFile.arrayBuffer())
    let off = false
    p.seek(0)
    await p.sound.setExternal({
      size: bytes.length,
      read(offset, count) {
        if (off) throw Error('Alternate unavailable')
        return bytes.subarray(offset, offset + count)
      },
    })
    window.disconnect = () => {
      off = true
    }
  })
  await wait(0)
  await page.evaluate(async () => {
    const p = window.player
    if (!(await p.sound.skipSilence())) throw Error('Scanned primary soundtrack')
  })
  await wait(1.42)
  await page.evaluate(() => {
    window.disconnect()
    window.player.seek(2.38)
  })
  await wait(2.38)
  assert.deepEqual(
    await page.evaluate(() => {
      const p = window.player
      return [
        p.playback.externalAudio,
        p.playback.externalAudioLost,
        window.stamp(),
        p.playback.duration === window.titleDuration,
      ]
    }),
    [false, true, 2.25, true],
  )
  // A slow alternate probe must bind to the latest seek. The embedded
  // track menu remains usable and its actual PCM must return on selection.
  await page.evaluate(async (url) => {
    const p = window.player
    await p.open(url, { protocol: 'file', software: true })
    const bytes = new Uint8Array(await window.wave(2).arrayBuffer())
    let release
    const gate = new Promise((resolve) => {
      release = resolve
    })
    const pending = p.sound.setExternal({
      size: bytes.length,
      async read(offset, count) {
        await gate
        return bytes.slice(offset, offset + count)
      },
    })
    p.seek(0.75)
    release()
    await pending
    if (!p.playback.externalAudio || p.playback.externalAudioLost)
      throw Error('Missing replacement audio')
  }, base + '/tracks.mkv')
  await wait(0.75)
  await page.click('#play')
  await wait(0.95, 'playing')
  await page.evaluate(async () => {
    const p = window.player
    await window.signal('alternate', [1, 0], [0, 1])
    await p.tracks.select('audio', null)
    if (p.playback.externalAudio) throw Error('External track still selected')
  })
  await wait(1.35, 'playing')
  await page.evaluate(async () => {
    await window.signal('embedded', [0.5], [0.5], () => 330)
    window.player.pause()
  })
  await page.evaluate(async (url) => {
    const p = window.player
    let requests = 0
    const slow = {
      size: 200000,
      read(_offset, _count, signal) {
        requests++
        return new Promise((_, reject) =>
          signal.addEventListener('abort', () => reject(signal.reason), { once: true }),
        )
      },
    }
    for (const cancel of [true, false]) {
      const controller = new AbortController()
      const before = requests
      const pending = p.sound.setExternal(slow, { signal: controller.signal }).then(
        () => false,
        (e) => e.name === 'AbortError',
      )
      const deadline = performance.now() + 4000
      while (requests === before && performance.now() < deadline)
        await new Promise((r) => setTimeout(r, 10))
      if (requests === before) throw Error('Reader did not start')
      if (cancel) controller.abort()
      else await p.open(url, { protocol: 'file' })
      if (!(await pending) || p.playback.externalAudio) throw Error('Stale external selection')
    }
    if (p.playback.externalAudioLost) throw Error('Loss leaked to new title')
    const report = await p.shutdown()
    if (report.forcedWorkers) throw Error('External shutdown')
  }, title)
  console.log(
    'Passed external soundtrack, onset',
    onset.toFixed(5),
    's, picture, seek, scan, failure, cancellation and reset',
  )
}
