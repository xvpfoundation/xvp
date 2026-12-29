import { event as eventBox } from './test-metadata.mjs'
import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { readFile } from 'node:fs/promises'
import { after, test } from 'node:test'
import { createServer } from 'vite'

const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, watch: null, hmr: false, ws: false },
  optimizeDeps: { noDiscovery: true },
})
after(() => server.close())
const { default: init } = await server.ssrLoadModule('/packages/xvp-web/generated/xvp.js')
const { StreamSound } = await server.ssrLoadModule('/packages/xvp-web/src/stream-sound.ts')
const { MediaOutput } = await server.ssrLoadModule('/packages/xvp-web/src/media-source.ts')
const { decoded, packets, setCodecAssets, deliver, SourceReadError } = await server.ssrLoadModule(
  '/packages/xvp-web/src/codecs.ts',
)
await init({ module_or_path: await readFile('packages/xvp-web/generated/xvp_bg.wasm') })

// The decoder modules are built separately, and CI does without them.
const decoders = {
  skip: !existsSync('packages/xvp-web/public/codecs/ffmpeg.wasm') && 'Run npm run codecs first',
}

function setup(t, receive) {
  const connection = new AbortController()
  const workers = []
  const played = []
  const sounds = []
  const video = Object.assign(new EventTarget(), {
    currentTime: 0,
    playbackRate: 1,
    volume: 1,
    duration: 60,
    buffered: { length: 0 },
  })
  t.mock.timers.enable({ apis: ['setTimeout'] })
  globalThis.window = { setTimeout }
  globalThis.HTMLMediaElement = { HAVE_METADATA: 1, HAVE_CURRENT_DATA: 2 }
  globalThis.Worker = class {
    constructor() {
      workers.push(this)
    }
    postMessage(data) {
      setImmediate(() => {
        if (!this.closed) receive(this, data)
      })
    }
    terminate() {
      this.closed = true
    }
  }
  globalThis.AudioBuffer = class {
    constructor({ length, sampleRate, numberOfChannels }) {
      Object.assign(this, { length, sampleRate, numberOfChannels })
      this.duration = length / sampleRate
      this.planes = Array.from({ length: numberOfChannels }, () => new Float32Array(length))
    }
    copyToChannel(data, channel) {
      this.planes[channel].set(data)
    }
    copyFromChannel(data, channel, first = 0) {
      data.set(this.planes[channel].subarray(first, first + data.length))
    }
  }
  const audio = {
    currentTime: 0,
    sampleRate: 48000,
    createGain: () => ({
      gain: { setValueAtTime() {}, setTargetAtTime() {} },
      connect() {},
    }),
    createBufferSource: () => ({
      playbackRate: {},
      connect() {},
      start(when, trim) {
        played.push(this.buffer.sampleRate)
        sounds.push({ when, trim, buffer: this.buffer, rate: this.playbackRate.value })
      },
      stop() {},
    }),
  }
  const player = { audio, equalizer: {}, setVolume() {} }
  const sound = new StreamSound(video, player, connection.signal)
  const buffer = Object.assign(new EventTarget(), {
    buffered: { length: 0 },
    appendBuffer() {
      queueMicrotask(() => this.dispatchEvent(new Event('updateend')))
    },
  })
  globalThis.MediaSource = class extends Blob {
    addSourceBuffer() {
      return buffer
    }
  }
  const output = new MediaOutput(
    video,
    connection.signal,
    () => {},
    () => {},
    sound,
  )
  // The engine gives up what is on its way when the viewer goes elsewhere.
  output.relocated = () => output.interrupt()
  video.dispatchEvent(new Event('loadeddata'))
  t.after(() => {
    connection.abort()
    delete globalThis.window
    delete globalThis.Worker
    delete globalThis.AudioBuffer
    delete globalThis.HTMLMediaElement
    delete globalThis.MediaSource
    delete globalThis.self
  })
  const append = (bytes, offset = 0) =>
    output.append(0, 'audio/mp4; codecs="mp4a.40.2"', bytes, offset, false)
  return { connection, workers, video, sound, played, sounds, audio, append, buffer, output }
}

test('a worker that cannot clone the Rust module still receives the original segment', async (t) => {
  const { output, workers, connection } = setup(t, (worker, job) => {
    assert.equal(job.remuxModule, undefined)
    assert.equal(job.file.size, 188)
    worker.onmessage({ data: { value: { origin: 1.5, bytes: new Uint8Array([1]) } } })
  })
  const send = Worker.prototype.postMessage
  const calls = t.mock.method(Worker.prototype, 'postMessage', function (job) {
    if (job.remuxModule) throw new DOMException('Cannot clone module', 'DataCloneError')
    return send.call(this, job)
  })
  assert.equal((await output.remux(new Uint8Array(188), connection.signal)).origin, 1.5)
  assert.equal(workers.length, 1)
  assert.equal(calls.mock.callCount(), 2)
  connection.abort()
})

test('a scrub within loaded media asks for nothing, and one worker serves every segment', async (t) => {
  let requests = 0
  const { connection, video, workers, output } = setup(t, (worker, job) => {
    assert.equal(job.track, 'fragment')
    assert.equal(job.remuxModule instanceof WebAssembly.Module, requests++ === 0)
    worker.onmessage({ data: { value: { origin: 0, bytes: new Uint8Array([1]) } } })
  })
  video.buffered = { length: 2, start: (i) => [0, 20][i], end: (i) => [16, 28][i] }
  let moved = 0
  output.relocated = () => moved++
  const seek = (time) => {
    video.currentTime = time
    video.dispatchEvent(new Event('seeking'))
    return moved
  }
  const remux = () => output.remux(new Uint8Array([0x47]), connection.signal)
  await remux()
  assert.equal(seek(4.25), 0)
  assert.equal(seek(20), 0)
  assert.equal(seek(16), 1, 'The first range ends here.')
  await remux()
  assert.equal(workers.length, 1)
  connection.abort()
  assert.equal(workers[0].closed, true)
})

test('preroll progress renews the worker deadline without acknowledging a pull', async (t) => {
  let now = 0
  t.mock.method(performance, 'now', () => now)
  const { connection, workers } = setup(t, () => {})
  const frames = []
  const reading = deliver(
    decoded(new Blob(), 'video', 30, connection.signal),
    connection.signal,
    () => true,
    () => assert.fail('Unexpected backpressure'),
    (frame) => frames.push(frame),
  )
  const advance = (ms) => {
    now += ms
    t.mock.timers.tick(ms)
  }
  await new Promise((resolve) => setImmediate(resolve))
  const [worker] = workers
  const pulls = t.mock.method(worker, 'postMessage')
  advance(12000)
  worker.onmessage({ data: { progress: true } })
  advance(12000)
  await new Promise((resolve) => setImmediate(resolve))
  assert.equal(pulls.mock.callCount(), 0)
  assert.deepEqual(frames, [])
  worker.onmessage({ data: { value: 'covering frame' } })
  await new Promise((resolve) => setImmediate(resolve))
  assert.deepEqual(frames, ['covering frame'])
  assert.equal(pulls.mock.callCount(), 1)
  const failure = assert.rejects(reading, /stopped responding/)
  advance(20000)
  await failure
  assert.equal(worker.closed, true)
})

test('only local compressed video reads ahead, bounded by both bytes and count', async (t) => {
  let size = 1,
    delivered = 0
  const { connection, workers } = setup(t, (worker) => {
    delivered++
    worker.onmessage({ data: { value: { byteLength: size } } })
  })
  const settle = async () => {
    for (let i = 0; i < 16; i++) await new Promise((resolve) => setImmediate(resolve))
  }
  for (const [bytes, expected] of [
    [1, 8],
    [300000, 4],
    [1048576, 1],
    [2000000, 1],
  ]) {
    size = bytes
    delivered = 0
    const input = packets(new Blob(), 'video', 0, connection.signal, false).getReader()
    await settle()
    assert.equal(delivered, expected)
    assert.equal((await input.read()).value.byteLength, size)
    await settle()
    assert.equal(delivered, expected + 1)
    await input.cancel()
    assert.equal(workers.at(-1).closed, true)
  }
  for (const [source, track] of [
    [new Blob(), 'audio'],
    ['https://xvp.invalid/movie', 'video'],
    [{ size: 4, read: () => assert.fail('host read') }, 'video'],
  ]) {
    delivered = 0
    const input = packets(source, track, 0, connection.signal, false).getReader()
    await settle()
    assert.equal(delivered, 0)
    await input.cancel()
    assert.equal(workers.at(-1).closed, true)
  }
})

for (const size of [13, 512 * 1024]) {
  test(
    'the first pull overlaps one bounded host read with worker startup at size ' + size,
    async (t) => {
      const count = Math.min(size, 256 * 1024)
      const calls = []
      const bytes = new Uint8Array(count).fill(13)
      const { connection } = setup(t, (worker, { file }) => {
        assert.deepEqual(calls, [[0, count]])
        file.port.onmessage = ({ data }) => {
          assert.deepEqual(data, bytes)
          file.port.close()
          worker.onmessage({ data: { done: true } })
        }
        file.port.postMessage({ offset: 0, count })
      })
      const reader = decoded(
        {
          size,
          read(offset, length) {
            calls.push([offset, length])
            return bytes
          },
        },
        'video',
        0,
        connection.signal,
      )
      await new Promise(setImmediate)
      assert.deepEqual(calls, [])
      assert.equal((await reader.read()).done, true)
      assert.deepEqual(calls, [[0, count]])
      assert.equal(bytes.byteLength, count)
    },
  )
}

test('a different worker request receives its validated range after the initial window', async (t) => {
  const calls = []
  const gate = Promise.withResolvers()
  const { connection } = setup(t, (worker, { file }) => {
    file.port.onmessage = ({ data }) => {
      assert.deepEqual(data, Uint8Array.of(7, 7))
      file.port.close()
      worker.onmessage({ data: { done: true } })
    }
    file.port.postMessage({ offset: 7, count: 2 })
    setImmediate(() => gate.resolve())
  })
  const reader = decoded(
    {
      size: 12,
      async read(offset, length) {
        calls.push([offset, length])
        await gate.promise
        return new Uint8Array(length).fill(offset)
      },
    },
    'audio',
    0,
    connection.signal,
  )
  assert.equal((await reader.read()).done, true)
  assert.deepEqual(calls, [
    [0, 12],
    [7, 2],
  ])
})

test('a cancelled initial window releases the host while the worker is opening', async (t) => {
  const started = Promise.withResolvers()
  const suspended = Promise.withResolvers()
  const { connection } = setup(t, () => {})
  const reader = decoded(
    {
      size: 12,
      read(offset, count, signal) {
        started.resolve(signal)
        return suspended.promise
      },
    },
    'audio',
    0,
    connection.signal,
  )
  const reading = reader.read()
  const signal = await started.promise
  connection.abort()
  assert.equal(signal.aborted, true)
  suspended.resolve(new Uint8Array(12))
  await assert.rejects(reading, { name: 'AbortError' })
})

test('an invalid or short first window fails the pending pull without a retry', async (t) => {
  const { connection } = setup(t, () => {})
  const read = t.mock.fn(() => new Uint8Array(1))
  for (const size of [0, 3]) {
    const reader = decoded({ size, read }, 'video', 0, connection.signal)
    await assert.rejects(reader.read(), SourceReadError)
  }
  assert.equal(read.mock.callCount(), 1)
})

test('a cancelled join closes just the unused portion of the refill', async (t) => {
  const requests = []
  const frames = Array.from({ length: 5 }, (_, i) => ({ i, close: t.mock.fn() }))
  const { connection, workers } = setup(t, (worker, job) => {
    requests.push(job?.track ?? job)
    if (job?.track === 'video') worker.onmessage({ data: { value: frames[0] } })
    else if (job === 'refill')
      worker.onmessage({ data: { value: frames[1], extra: frames.slice(2) } })
    else assert.fail('Unexpected request')
  })
  const consumed = []
  await deliver(
    decoded(new Blob(), 'video', 1, connection.signal, undefined, undefined, () => true),
    connection.signal,
    () => true,
    () => assert.fail('Unexpected backpressure'),
    (frame) => {
      consumed.push(frame.i)
      if (frame.i === 2) connection.abort()
    },
  )
  assert.deepEqual(requests, ['video', 'refill'])
  assert.deepEqual(consumed, [0, 1, 2])
  assert.deepEqual(
    frames.map((f) => f.close.mock.callCount()),
    [0, 0, 0, 1, 1],
  )
  assert.equal(workers[0].closed, true)
})

for (const timing of ['queued', 'waiting', 'cancel']) {
  test('split join refill handles a second transfer while ' + timing, async (t) => {
    const requests = []
    const frames = Array.from({ length: 8 }, (_, i) => ({ i, close: t.mock.fn() }))
    const { connection, workers } = setup(t, (worker, job) => {
      requests.push(job?.track ?? job)
      if (job?.track === 'video') worker.onmessage({ data: { value: frames[0] } })
      else if (job === 'refill' && requests.length === 2) {
        worker.onmessage({ data: { value: frames[1], extra: frames.slice(2, 5), more: true } })
        const second = () =>
          worker.onmessage({ data: { value: frames[5], extra: frames.slice(6) } })
        if (timing === 'waiting') setImmediate(second)
        else second()
      } else worker.onmessage({ data: { done: true } })
    })
    const consumed = []
    await deliver(
      decoded(new Blob(), 'video', 1, connection.signal, undefined, undefined, () => true),
      connection.signal,
      () => true,
      () => assert.fail('Unexpected backpressure'),
      (frame) => {
        consumed.push(frame.i)
        if (timing === 'cancel' && frame.i === 2) connection.abort()
      },
    )
    const cancel = timing === 'cancel'
    assert.deepEqual(requests, cancel ? ['video', 'refill'] : ['video', 'refill', 'refill4'])
    assert.deepEqual(consumed, cancel ? [0, 1, 2] : [0, 1, 2, 3, 4, 5, 6, 7])
    for (const f of frames) assert.equal(f.close.mock.callCount(), Number(cancel && f.i > 2))
    assert.equal(workers[0].closed, true)
  })
}

test('overlapping grants drain the last short batch before EOF', async (t) => {
  const frames = Array.from({ length: 11 }, (_, i) => ({ i, close: t.mock.fn() }))
  const requests = []
  const { connection, workers } = setup(t, (worker, job) => {
    requests.push(job?.track ?? job)
    if (job?.track === 'video') worker.onmessage({ data: { value: frames[0] } })
    else if (job === 'refill') {
      worker.onmessage({ data: { value: frames[1], extra: frames.slice(2, 5), more: true } })
      worker.onmessage({ data: { value: frames[5], extra: frames.slice(6, 8) } })
    } else if (job === 'refill4') {
      worker.onmessage({ data: { value: frames[8], extra: frames.slice(9) } })
      // Let the reader consume just one picture before EOF.
      room = false
    } else if (job === 'refill3') {
      worker.onmessage({ data: { done: true } })
      room = true
      resume()
    } else assert.fail('Unexpected request')
  })
  let room = true,
    resume
  const consumed = []
  await deliver(
    decoded(new Blob(), 'video', 1, connection.signal, undefined, undefined, () => true),
    connection.signal,
    () => room,
    () =>
      new Promise((resolve) => {
        resume = resolve
      }),
    (frame) => consumed.push(frame.i),
  )
  assert.deepEqual(requests, ['video', 'refill', 'refill4', 'refill3'])
  assert.deepEqual(
    consumed,
    frames.map((f) => f.i),
  )
  assert.ok(frames.every((f) => !f.close.mock.callCount()))
  assert.equal(workers[0].closed, true)
})

// Run the real worker module in-process with simulated messaging, Media
// Source and audio devices. No FFmpeg executable or network.
let runs = 0
async function realDecoder(t) {
  const context = setup(t, (_, data) => self.onmessage({ data }))
  const binary = await readFile('packages/xvp-web/public/codecs/ffmpeg.wasm')
  const decoderWasm = 'https://xvp.invalid/ffmpeg.wasm'
  const loads = t.mock.method(globalThis, 'fetch', async (url) => {
    assert.equal(url, decoderWasm)
    return new Response(binary, { headers: { 'Content-Type': 'application/wasm' } })
  })
  setCodecAssets({ decoder: '/packages/xvp-web/public/codecs/ffmpeg.mjs', decoderWasm })
  globalThis.self = {
    postMessage(message, options) {
      const data = structuredClone(message, options)
      setImmediate(() => context.workers.at(-1)?.onmessage?.({ data }))
    },
  }
  await server.ssrLoadModule('/packages/xvp-web/src/codec-worker.ts?run=' + runs++)
  return { ...context, loads }
}

// Twelve AAC-LC frames of one 440 Hz tone, 48 kHz mono.
const tone = Buffer.from(
  '//FMQA9f/NwATGF2YzYzLjEuMTAyAAJonVGYxL0lh0LrxnzJxqtXki5JJHhE/9bGSxv+7/hzracq8DHfmLym4X8L9VMjYTVzVzO3yy5cvHjVV8suXLx48eOWaaKLjx4xTZYoovDezu8fHuweouqeXusequA81dW83cD/8UxAED/8ATSQ2srdVkuLJcQU4b/fjjTa1/28fv51rjX/p6/fzrXGv/7V/jzrWtDanZu21KUNZbLPcKL3+ygYN0D6UK+lA+n01mA+n0+lAH0+n01ga560WLVJ/Nt0iEMTPlEz5RM+XyiJg+Xy4xMHy+XEmCy56zgSEhISEhISE8D/8UxAB7/8ATruivpmT9P6fr1xxxxOpqaau5G7clgf4Ml9z4+Mxk++gD4zAZ9AGT4Az+4HxmMM/uAfxYBw//FMQAe//AEELomCvTOe/+P/4v/L/f/N1c1jXPx3dZTv13cCKKJa9BjRRRRRRfmVQhWtb6sVakIKjqJw4P/xTEAHn/wBBi6Joq0zfP/T/6/7f+3+bSVbUZXW9uysiD6btyEKIqN30oZRQaxG3r5TI2sKeO80rLLw4P/xTEAHn/wBCC6KAn0znn+//1/n/9P5JK0mee5bbtvcgfKedJ2NnnnnnOo4VsUec+9TfdYjXVvXliHFwP/xTEAH//wBBC6Jwp0Ih0jvv+//1/n/9P8ZJFmdc113bwsug888dKo4HnnnnnmM7++ZJOWuScySxKSc8ESxwP/xTEAHf/wBAi6Jgr0znv/p/9f9//L/Oqksl1NxTvbl0F0dKEMIqKKKOija2IxjSPqO0XqNsbEtowx4//FMQAef/AEGLonCnTN9/8f/xf+X+/+11JJXHjzzwyO69yB8oolr2mNFFEUUURFEhXVUVVGKAlVW/vhw//FMQAd//AEILpFizTN8/3/+v8//P+1Ly7XkZrDs12sAkSJijzVRCQkJCZz6Nc59NZwSlJYlKZKQww7/8UxAB7/8AQYuieKNM57/1//b9//y/mqtpdVrF4ds5l0OaedJ2MPPPPPPOpU55z0ZLUupkuhbtUdlXuwc//FMQAff/AFALor6ZVZ/4/x+NTU1dxJJJbikixj1XdTqsa7o9tXhJhj1Xb9tWEh8Y7t96ME1lGypch8TXR8=',
  'base64',
)
const sizes = [122, 129, 61, 61, 60, 60, 63, 59, 60, 59, 61, 62]
const half = sizes.slice(0, 6).reduce((sum, size) => sum + size, 0)
const joined = (sounds) => sounds.flatMap(({ buffer }) => [...buffer.planes[0]])

test('adaptive audio joins consecutive fragments to the sample', decoders, async (t) => {
  const { append, video, sounds } = await realDecoder(t)
  // The uncut recording, then the same one cut in two, then its second half
  // right after itself, which does not continue anything.
  await append(tone)
  await append(tone.subarray(0, half), 1)
  await append(tone.subarray(half), 1 + (6 * 1024) / 48000)
  await append(tone.subarray(half), 2)
  for (const position of [0, 1, 2]) {
    video.currentTime = position
    video.dispatchEvent(new Event('playing'))
    video.dispatchEvent(new Event('seeking'))
  }
  const whole = joined(sounds.slice(0, 12))
  assert.equal(whole.length, 12 * 1024)
  // AAC fills quiet bands with noise that differs on each run.
  const error = (samples, start) =>
    samples.reduce((worst, x, i) => Math.max(worst, Math.abs(x - whole[start + i])), 0)
  assert.ok(error(joined(sounds.slice(12, 24)), 0) < 0.005)
  assert.ok(error(joined(sounds.slice(24, 25)), 6 * 1024) > 0.05)
  assert.ok(error(joined(sounds.slice(25, 30)), 7 * 1024) < 0.005)
})

test(
  'adaptive audio resumes after a seek to loaded media and keeps its pitch',
  decoders,
  async (t) => {
    const { append, video, sounds, sound, audio } = await realDecoder(t)
    for (let i = 0; i < 4; i++) await append(tone, i * 0.256)
    video.readyState = 4
    video.dispatchEvent(new Event('playing'))
    const events = (position) => {
      sounds.length = 0
      video.currentTime = position
      video.dispatchEvent(new Event('seeking'))
      video.dispatchEvent(new Event('seeked'))
    }
    // WebKit sends no playing event here. Do not play while paused.
    events(0.5)
    assert.ok(sounds.length)
    video.paused = true
    events(0.25)
    assert.equal(sounds.length, 0)
    video.paused = false
    video.dispatchEvent(new Event('playing'))

    sounds.length = 0
    video.playbackRate = 2
    video.dispatchEvent(new Event('ratechange'))
    assert.ok(sounds.length > 4)
    for (const [i, { when, trim, buffer, rate }] of sounds.entries()) {
      assert.equal(rate, 2)
      const next = sounds[i + 1]
      if (next) assert.ok(Math.abs(when + (buffer.duration - trim) / 2 - next.when) < 0.0001)
    }
    const samples = joined(sounds).slice(2400, 14400)
    const crossings = samples.filter((x, i) => i && samples[i - 1] < 0 && x >= 0).length
    // Played twice as fast, 220 Hz sounds like the original 440 Hz. The cut
    // between two repeats of the clip can add a crossing.
    assert.ok(Math.abs(crossings - (220 * samples.length) / 48000) < 4, `${crossings}`)

    // The element stood still for 60 ms. Move all of the sound, not just the rest.
    sounds.length = 0
    audio.currentTime += 0.06
    sound.tick()
    assert.ok(sounds.length > 4)
    sounds.length = 0
    audio.currentTime += 0.01
    video.currentTime += 0.02
    sound.tick()
    assert.ok(sounds.length < 4)
  },
)

test(
  'one FFmpeg worker handles successive AAC fragments, then expires when idle',
  decoders,
  async (t) => {
    const { workers, append, played, video, sound, loads } = await realDecoder(t)
    // Six silent mono AAC-LC access units at 48 and 44.1 kHz, respectively.
    await append(Buffer.from('fff14c40017ffc01182007'.repeat(6), 'hex'))
    assert.equal(sound.active, true)
    t.mock.timers.tick(10000)
    await append(Buffer.from('fff15040017ffc01182007'.repeat(6), 'hex'), 0.15)
    video.dispatchEvent(new Event('playing'))
    assert.deepEqual(played, [...Array(6).fill(48000), ...Array(6).fill(44100)])
    assert.equal(loads.mock.callCount(), 1)
    assert.equal(workers.length, 1)
    assert.equal(workers[0].onmessage, null)
    t.mock.timers.tick(14999)
    assert.ok(!workers[0].closed)
    t.mock.timers.tick(1)
    assert.ok(workers[0].closed)
  },
)

test('a cancelled transfer discards its partial samples and worker, preserving buffered audio', async (t) => {
  const paused = Promise.withResolvers()
  let fragment = 0
  const { workers, append, video, played, connection } = setup(t, (worker, job) => {
    if (job) {
      const rate = [48000, 44100, 32000][fragment++]
      const value = { samples: new Float32Array(128), channels: 1, rate, timestamp: 0 }
      worker.onmessage({ data: { value } })
    } else if (fragment === 2) paused.resolve()
    else worker.onmessage({ data: { done: true } })
  })
  const bytes = Uint8Array.of(1)
  await append(bytes)
  const pending = append(bytes, 0.1)
  await paused.promise
  video.dispatchEvent(new Event('playing'))
  assert.deepEqual(played, [48000])
  video.dispatchEvent(new Event('seeking'))
  await assert.rejects(pending, { name: 'AbortError' })
  assert.ok(workers[0].closed)
  assert.equal(workers[0].onmessage, null)
  await append(bytes, 0.1)
  video.currentTime = 0.1
  video.dispatchEvent(new Event('playing'))
  assert.deepEqual(played, [48000, 32000])
  connection.abort()
  assert.ok(workers[1].closed)
})

test('a failed drain terminates the worker and falls back to native audio', async (t) => {
  const { workers, append, video, sound } = setup(t, (worker, job) => {
    const value = { samples: new Float32Array(128), channels: 1, rate: 48000, timestamp: 0 }
    worker.onmessage({ data: job ? { value } : { error: 'drain failed' } })
  })
  await append(Uint8Array.of(1))
  assert.ok(workers[0].closed)
  assert.equal(workers[0].onmessage, null)
  assert.equal(video.muted, false)
  assert.equal(sound.active, false)
  await append(Uint8Array.of(2))
  assert.equal(workers.length, 1)
})

test('a stopped video clock cannot replay the same sound every 50 ms', async (t) => {
  const { append, audio, video, sound, sounds } = setup(t, (worker, job) => {
    const value = { samples: new Float32Array(4800), channels: 1, rate: 48000, timestamp: 0 }
    worker.onmessage({ data: job ? { value } : { done: true } })
  })
  await append(Uint8Array.of(1))
  video.dispatchEvent(new Event('playing'))
  for (let i = 0; i < 10; i++) {
    audio.currentTime += 0.06
    sound.tick()
  }
  assert.equal(sounds.length, 2, 'one correction until the video advances')
  video.currentTime = 0.02
  sound.tick()
  assert.equal(sounds.length, 3)
  assert.ok(Math.abs(sounds.at(-1).trim - 0.02) < 0.0001)
})

test('only committed sound can follow a seek without clearing the output', async (t) => {
  const { append, buffer, output, sound } = setup(t, (worker, job) => {
    const value = { samples: new Float32Array(4800), channels: 1, rate: 48000, timestamp: 0 }
    worker.onmessage({ data: job ? { value } : { done: true } })
  })
  const stale = new Set()
  await append(Uint8Array.of(1), 1)
  buffer.buffered = { length: 1, start: () => 1, end: () => 1.1 }
  assert.equal(output.held(stale).length, 0)
  assert.equal(output.held(stale, 1.2).length, 0)
  assert.deepEqual([...output.held(stale, 1.05)], [0, 1, 1.1])
  sound.removeBefore(1.1)
  assert.equal(output.held(stale, 1.05).length, 0)
})

test('only an accepted MSE append may publish audio, including during an unbuffered seek', async (t) => {
  const { append, buffer, video, sound, played } = setup(t, (worker, job) => {
    const value = { samples: new Float32Array(128), channels: 1, rate: 48000, timestamp: 0 }
    worker.onmessage({ data: job ? { value } : { done: true } })
  })
  const bytes = Uint8Array.of(1)
  const accept = buffer.appendBuffer
  for (const event of ['error', 'abort', 'seeking']) {
    const started = Promise.withResolvers()
    buffer.appendBuffer = () => started.resolve()
    const pending = append(bytes)
    await started.promise
    assert.equal(sound.active, false)
    if (event === 'seeking') video.dispatchEvent(new Event('seeking'))
    else buffer.dispatchEvent(new Event(event))
    buffer.dispatchEvent(new Event('updateend'))
    await assert.rejects(pending, event === 'seeking' ? { name: 'AbortError' } : /rejected/)
  }
  buffer.appendBuffer = () => {
    throw new Error('Quota exceeded')
  }
  await assert.rejects(append(bytes), /Quota exceeded/)
  buffer.appendBuffer = accept
  await append(bytes)
  video.dispatchEvent(new Event('playing'))
  assert.deepEqual(played, [48000])
})

test('disconnecting during decode releases the worker and invalidates pending callbacks', async (t) => {
  const { workers, append, connection, sound } = setup(t, () => connection.abort())
  await assert.rejects(append(Uint8Array.of(1)), { name: 'AbortError' })
  assert.equal(sound.active, false)
  assert.ok(workers[0].closed)
  assert.equal(workers[0].onmessage, null)
  assert.equal(workers[0].onerror, null)
  assert.equal(workers[0].onmessageerror, null)
})

test('switching from mapped fMP4 to TS gives WebKit audio exactly one movie header', async (t) => {
  const inputs = []
  const { output, append, buffer, connection } = setup(t, (worker, job) => {
    if (job.track === 'fragment') {
      const value = { origin: 1.5, bytes: new TextEncoder().encode('TS-init+media') }
      worker.onmessage({ data: { value } })
    } else {
      assert.equal(job.track, 'fragment-audio')
      inputs.push(job.file.text())
      worker.onmessage({ data: { done: true } })
    }
  })
  const appendMap = (name) =>
    output.append(0, 'audio/mp4; codecs="mp4a.40.2"', Buffer.from(name), 0, true)
  const remux = async () =>
    append((await output.remux(Uint8Array.of(0x47), connection.signal)).bytes)
  await appendMap('old-init+')
  const accept = buffer.appendBuffer
  buffer.appendBuffer = () => {
    throw new Error('Quota exceeded')
  }
  await assert.rejects(remux(), /Quota exceeded/)
  buffer.appendBuffer = accept
  await append(Buffer.from('retry'))
  await remux()
  await append(Buffer.from('unmapped'))
  await appendMap('new-init+')
  await append(Buffer.from('next'))
  assert.deepEqual(await Promise.all(inputs), [
    'TS-init+media',
    'old-init+retry',
    'TS-init+media',
    'unmapped',
    'new-init+next',
  ])
})

test('failed or superseded appends cannot publish timed metadata', async (t) => {
  const { buffer, output, video } = setup(t, () =>
    assert.fail('Video metadata should not open a sound worker'),
  )
  const append = (bytes) => output.append(0, 'video/mp4; codecs="avc1.640015"', bytes, 2, false)
  const cue = eventBox('urn:test', 250, Buffer.of(42))
  const accept = buffer.appendBuffer
  for (const name of ['error', 'abort', 'seeking']) {
    buffer.appendBuffer = () => {}
    const pending = append(cue)
    assert.deepEqual(output.metadataBetween(0, 5), [])
    if (name === 'seeking') video.dispatchEvent(new Event(name))
    else buffer.dispatchEvent(new Event(name))
    buffer.dispatchEvent(new Event('updateend'))
    await assert.rejects(pending, name === 'seeking' ? { name: 'AbortError' } : /rejected/)
    assert.deepEqual(output.metadataBetween(0, 5), [])
  }
  buffer.appendBuffer = accept
  const bad = Buffer.from(cue)
  bad.writeUInt32BE(0, 12)
  const media = Buffer.concat([bad, cue])
  output.connect(Promise.resolve())
  await append(media)
  assert.deepEqual(output.metadataBetween(0, 5), [])
  assert.deepEqual(media, Buffer.concat([bad, cue]))
  output.connect()
  await append(media)
  assert.equal(media.toString('ascii', 4, 8), 'free')
  assert.deepEqual(media.subarray(8), Buffer.concat([bad.subarray(8), cue]))
  assert.deepEqual(
    output.metadataBetween(0, 5).map((e) => e.start),
    [2.25],
  )
  buffer.buffered = { length: 0 }
  await output.clear(0, 3)
  assert.deepEqual(output.metadataBetween(0, 5), [])
})

test('a place to start counts until the picture is there, or the viewer leaves', (t) => {
  const { output, video } = setup(t, () => {})
  const happens = (name) => video.dispatchEvent(new Event(name))
  output.startAt(6)
  video.currentTime = 0
  assert.equal(output.position(), 6, 'an element without media can forget it')
  happens('seeked')
  assert.equal(output.position(), 6)
  // The first picture can be a little later.
  video.currentTime = 6.07
  happens('seeked')
  video.currentTime = 9
  assert.equal(output.position(), 9, 'playback went on')

  output.startAt(6)
  output.startAt(0)
  assert.deepEqual([output.position(), video.currentTime], [0, 0])
})

test('WebKit gets the seek again once its first partial fragment covers it', (t) => {
  const { output, video } = setup(t, () => {})
  t.mock.getter(globalThis, 'navigator', () => ({ vendor: 'Apple Computer, Inc.' }))
  const targets = []
  Object.defineProperty(video, 'currentTime', {
    get: () => targets.at(-1),
    set(time) {
      targets.push(time)
    },
  })
  video.seeking = true
  for (const ready of [2, 1, 3, 4]) {
    targets.length = 0
    video.readyState = ready
    video.buffered = { length: 0 }
    output.startAt(3.375)
    output.settle()
    assert.deepEqual(targets, [3.375])
    video.buffered = { length: 1, start: () => 3.2, end: () => 3.5 }
    output.settle()
    output.settle()
    assert.deepEqual(targets, [3.375, 3.375])
  }
  // An unrelated append during a buffered seek must not restart it.
  targets.length = 0
  output.startAt(3.25)
  output.settle()
  assert.deepEqual(targets, [3.25])
})

async function aac(t, fail) {
  const { default: files } = await server.ssrLoadModule('/packages/xvp-web/generated/files.js')
  await files({ module_or_path: await readFile('packages/xvp-web/generated/files_bg.wasm') })
  const chunks = []
  globalThis.EncodedAudioChunk = class {
    constructor(fields) {
      Object.assign(this, fields)
    }
  }
  globalThis.AudioDecoder = class {
    constructor({ output }) {
      this.output = output
    }
    configure(config) {
      this.config = config
      chunks.push([])
    }
    decode({ timestamp, data }) {
      assert.ok(data.length)
      chunks.at(-1).push(timestamp)
      if (fail && chunks.at(-1).length > 1) throw new Error('Rejected packet')
      this.output({
        timestamp,
        numberOfFrames: 1024,
        numberOfChannels: this.config.numberOfChannels,
        sampleRate: this.config.sampleRate,
        copyTo(plane) {
          plane.fill(0.25)
        },
        close() {},
      })
    }
    flush() {
      return Promise.resolve()
    }
    close() {}
  }
  t.after(() => {
    delete globalThis.AudioDecoder
    delete globalThis.EncodedAudioChunk
  })
  const file = new Uint8Array(await readFile('testdata/stream/english.mp4'))
  const context = fail ? await realDecoder(t) : setup(t, assert.fail)
  await context.output.append(0, 'audio/mp4; codecs="mp4a.40.2"', file.subarray(0, 765), 0, true)
  await context.append(file.subarray(765, 6894))
  await context.append(file.subarray(6894, 13401))
  return { ...context, chunks, file }
}

test('clear AAC primes only the next contiguous fragment and never replays the priming packet', async (t) => {
  const { chunks, file, sounds, video, workers, append, sound } = await aac(t, false)
  assert.equal(sound.webCodecs, true)
  assert.equal(workers.length, 0)
  assert.equal(chunks[0][0], -21333)
  assert.equal(chunks[1][0], chunks[0].at(-1))
  assert.equal(chunks[1][1], 1920000)
  video.currentTime = 1.92
  video.dispatchEvent(new Event('playing'))
  assert.ok(sounds.length)
  assert.equal(sounds[0].when, 0)
  assert.equal(sounds[0].trim, 0)
  assert.equal(sounds[0].buffer.planes[0][0], 0.25)
  await append(file.subarray(19825, 26299))
  assert.equal(chunks[2].length, 94)
})

test(
  'a late AAC rejection restarts the entire fragment once on the worker',
  decoders,
  async (t) => {
    const { chunks, sounds, video, sound } = await aac(t, true)
    assert.equal(chunks.length, 1)
    assert.equal(sound.webCodecs, false)
    video.dispatchEvent(new Event('playing'))
    assert.ok(sounds.length)
    assert.ok(sounds.every(({ buffer }) => buffer.planes[0][0] !== 0.25))
  },
)
