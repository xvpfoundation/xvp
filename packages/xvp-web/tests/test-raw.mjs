import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { join } from 'node:path'
import { corpus } from '../../../lab/shared/generate.mjs'
import { setTimeout as delay } from 'node:timers/promises'

export async function checkRaw(page, source) {
  const result = await page.evaluate(async (url) => {
    const probes = []
    const post = Worker.prototype.postMessage
    Worker.prototype.postMessage = function (message, ...args) {
      if (message?.track === 'probe') probes.push(message.software)
      return post.call(this, message, ...args)
    }
    const canvas = new OffscreenCanvas(100, 50)
    const context = canvas.getContext('2d', { willReadFrequently: true })
    let peak = 0,
      prior,
      busy = false,
      samples = 0
    const frames = []
    const counts = await window.decodeFile(url, {
      start: 1.25,
      end: 2.25,
      async onVideo(frame, time) {
        if (busy || prior?.codedWidth) throw Error('Overlapping frame loan')
        busy = true
        prior = frame
        await new Promise((resolve) => setTimeout(resolve, 2))
        context.drawImage(frame, 0, 0, 100, 50)
        const pixels = context.getImageData(0, 0, 100, 50).data
        let bits = 0
        for (let i = 0; i < 5; i++) if (pixels[4 * (202 + 5 * i)] > 128) bits |= 1 << i
        frames.push([time, bits / 4])
        busy = false
      },
      onAudio({ planes, sampleRate, position }) {
        if (planes.length !== 2 || sampleRate !== 48000) throw Error('Unexpected PCM layout')
        if (Math.abs(position - 1.25 - samples / sampleRate) > 0.000002)
          throw Error('PCM gap ' + position + ' at ' + samples)
        for (const plane of planes) for (const n of plane) peak = Math.max(peak, Math.abs(n))
        samples += planes[0].length
      },
    })
    Worker.prototype.postMessage = post
    return { counts, samples, peak, frames, probes, closed: prior.codedWidth === 0 }
  }, source)
  assert.deepEqual(result.probes, [true])
  // This fixture stores millisecond PTS. Compare every frame to the
  // original timestamps rather than synthesizing a 24 Hz grid.
  const reference = JSON.parse(
    execFileSync(
      'ffprobe',
      [
        '-v',
        'error',
        '-select_streams',
        'v:0',
        '-show_entries',
        'frame=pts_time',
        '-of',
        'json',
        join(corpus().dir, 'mp4-h264-aac.mp4'),
      ],
      { encoding: 'utf8' },
    ),
  )
    .frames.map((f) => Number(f.pts_time))
    .filter((t) => t >= 1.25 && t < 2.25)
  assert.deepEqual(
    result.frames.map(([time]) => time),
    reference,
  )
  assert.deepEqual(result.counts, { pictures: 24, samples: 48000 })
  assert.equal(result.samples, 48000)
  assert.ok(result.peak > 0.01 && result.peak < 1)
  assert.ok(result.closed)
  for (const [i, [, stamp]] of result.frames.entries()) {
    assert.equal(stamp, 1.25 + Math.floor(i / 6) / 4)
  }
  await page.evaluate(async (url) => {
    const fail = async (promise, name) => {
      const actual = await promise.then(
        () => '',
        (e) => e.name,
      )
      if (actual !== name) throw Error('Expected ' + name + ', got ' + actual)
    }
    const decode = window.decodeFile
    const onVideo = () => {}
    for (const options of [
      { end: 0, onVideo },
      { end: 301, onVideo },
      { end: 1, start: NaN, onVideo },
    ])
      await fail(decode(url, options), 'RangeError')
    await fail(decode(url, { end: 1 }), 'TypeError')
    await fail(decode(url, { end: 1, onVideo, onPixels() {} }), 'TypeError')
    await fail(decode(url, { end: 1, onPixels: 1 }), 'TypeError')
    const nativeStop = new AbortController()
    let retained
    let delivered = 0
    await fail(
      decode(url, {
        end: 1,
        signal: nativeStop.signal,
        onPixels(frame) {
          delivered++
          retained = frame
          nativeStop.abort()
          return new Promise(() => {})
        },
      }),
      'AbortError',
    )
    if (
      delivered !== 1 ||
      retained?.format !== 'yuv420p' ||
      retained.data.length !== (480 * 270 * 3) / 2 ||
      retained.data.buffer.byteLength !== retained.data.length
    )
      throw Error('Incorrect native YUV delivery or ownership')
    const first = retained.data.slice()
    let active = false
    const raw = await decode(url, {
      start: 1.25,
      end: 1.5,
      async onPixels(frame, time) {
        if (active || frame.width !== 480 || frame.height !== 270 || time < 1.25 || time >= 1.5)
          throw Error('Invalid pixel delivery')
        active = true
        frame.data.fill(0)
        await new Promise((resolve) => setTimeout(resolve, 5))
        active = false
      },
    })
    if (raw.pictures !== 6 || !first.some(Boolean) || first.some((v, i) => retained.data[i] !== v))
      throw Error('Aliased native frames')
    const RealWorker = window.Worker
    const fault = URL.createObjectURL(
      new Blob(["self.onmessage = () => { throw Error('Injected probe failure') }"], {
        type: 'text/javascript',
      }),
    )
    try {
      window.Worker = class extends RealWorker {
        constructor() {
          super(fault, { type: 'module' })
        }
      }
      // Workers prepared before the fault still serve the first jobs.
      let reason = ''
      for (let job = 0; job < 4 && !reason; job++)
        reason = await decode(url, { end: 1, onVideo }).then(
          () => '',
          (error) => error.message,
        )
      if (!reason.includes('worker stopped unexpectedly')) throw Error('Lost worker failure')
    } finally {
      window.Worker = RealWorker
    }
    // Workers prepared during the fault still fail the first jobs after it.
    let healthy = false
    for (let job = 0; job < 4 && !healthy; job++)
      healthy = await decode(url, { end: 0.1, onVideo }).then(
        () => true,
        () => false,
      )
    if (!healthy) throw Error('Decoding did not recover from failed workers')
    URL.revokeObjectURL(fault)
    let released
    await fail(
      decode(url, {
        end: 1,
        onVideo(frame) {
          released = frame
          throw Error('Consumer rejected')
        },
      }),
      'Error',
    )
    if (!released || released.codedWidth) throw Error('Rejected frame retained')
    const stop = new AbortController()
    const pending = Promise.withResolvers()
    const seen = []
    const stalled = () =>
      decode(url, {
        end: 1,
        signal: stop.signal,
        onVideo(frame) {
          seen.push(frame)
          if (seen.length === 2) pending.resolve()
          return new Promise(() => {})
        },
      })
    const jobs = Promise.all([fail(stalled(), 'AbortError'), fail(stalled(), 'AbortError')])
    await Promise.race([
      pending.promise,
      new Promise((_, reject) => setTimeout(() => reject(Error('Missing frames')), 6000)),
    ])
    await fail(decode(url, { end: 1, onVideo }), 'RangeError')
    stop.abort()
    await jobs
    if (seen.length !== 2 || seen.some((f) => f.codedWidth)) throw Error('Aborted frame retained')
    if (document.querySelector('canvas,video,audio') || window.openedAudio)
      throw Error('Decode mounted an output')
    const next = await decode(url, { end: 0.25, onVideo })
    if (next.pictures !== 6) throw Error('Decode capacity did not recover')
  }, source)
  // Prepared workers wait 3 s for another decodeFile() call.
  for (let i = 0; i < 120 && page.workers().length; i++) await delay(50)
  assert.equal(page.workers().length, 0)
  console.log('Passed raw timestamped frames, PCM, cancellation, backpressure and worker cleanup')
}
