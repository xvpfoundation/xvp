import assert from 'node:assert/strict'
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
await init({ module_or_path: await readFile('packages/xvp-web/generated/xvp_bg.wasm') })
const { SoundStage } = await server.ssrLoadModule('/packages/xvp-web/src/pitch.ts')
const { Voices } = await server.ssrLoadModule('/packages/xvp-web/src/voice.ts')

const RATE = 48000
const LENGTH = 1024

globalThis.AudioBuffer = class {
  constructor({ length, sampleRate, numberOfChannels }) {
    Object.assign(this, { length, sampleRate, numberOfChannels, duration: length / sampleRate })
    this.planes = Array.from({ length: numberOfChannels }, () => new Float32Array(length))
  }
  copyToChannel(data, channel) {
    this.planes[channel].set(data)
  }
  copyFromChannel(data, channel, first = 0) {
    data.set(this.planes[channel].subarray(first, first + data.length))
  }
}

function setup(t, { pitch = 0, speed = 1, channels = 1, curve } = {}) {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  globalThis.window = { setTimeout }
  globalThis.document = { hidden: false }
  t.after(() => {
    delete globalThis.window
    delete globalThis.document
  })
  const queue = {
    clips: [],
    silenced: 0,
    sound: (timestamp, duration, buffer) => queue.clips.push({ timestamp, duration, buffer }),
    silence: () => queue.silenced++,
    clear_sound: () => (queue.clips = []),
    sound_span() {
      const [first, last] = [queue.clips[0], queue.clips.at(-1)]
      return first ? last.timestamp / 1e6 + last.duration - first.timestamp / 1e6 : 0
    },
  }
  let ready = 0
  const stage = new SoundStage(queue, pitch, speed, () => ready++, 0, curve)
  t.after(() => stage.dispose())
  const blocks = []
  const feed = (count) => {
    for (let n = 0; n < count; n++) {
      const buffer = new AudioBuffer({
        length: LENGTH,
        sampleRate: RATE,
        numberOfChannels: channels,
      })
      const first = blocks.length * LENGTH
      for (const plane of buffer.planes)
        for (let i = 0; i < LENGTH; i++)
          plane[i] = 0.5 * Math.sin((2 * Math.PI * 440 * (first + i)) / RATE)
      blocks.push(buffer)
      stage.push({ timestamp: (first * 1e6) / RATE, buffer })
    }
  }
  return { queue, stage, blocks, feed, ready: () => ready, timers: t.mock.timers }
}

// Clips must follow each other to the sample. Return them as one signal.
function join(clips) {
  for (const [i, clip] of clips.entries())
    if (i) {
      const previous = clips[i - 1]
      const edge = previous.timestamp + previous.duration * 1e6
      assert.ok(Math.abs(clip.timestamp - edge) < 1, `Gap of ${clip.timestamp - edge} µs`)
    }
  return Float32Array.from(clips.flatMap(({ buffer }) => [...buffer.planes[0]]))
}

// The frequency a listener hears when the transport plays at a speed.
function heard(samples, speed) {
  const inner = samples.subarray(4800, samples.length - 4800)
  let crossings = 0
  let first, last
  for (let i = 1; i < inner.length; i++)
    if (inner[i - 1] < 0 && inner[i] >= 0) {
      const at = i - inner[i] / (inner[i] - inner[i - 1])
      first ??= at
      last = at
      crossings++
    }
  return (((crossings - 1) * RATE) / (last - first)) * speed
}

for (const speed of [0.25, 0.5, 0.75, 1.25, 1.5, 2, 2.5, 3])
  test(`a voice keeps its pitch at ${speed}x`, (t) => {
    const { queue, stage, feed } = setup(t, { speed, channels: 2 })
    feed(60)
    stage.finish()
    const samples = join(queue.clips)
    assert.equal(samples.length, 60 * LENGTH)
    assert.ok(Math.abs(heard(samples, speed) - 440) < 1, `Heard ${heard(samples, speed)} Hz`)
  })

test('normal speed and rate-linked pitch pass every decoded buffer on untouched', (t) => {
  const { queue, stage, blocks, feed } = setup(t)
  feed(30)
  assert.ok(queue.clips.every(({ buffer }, i) => buffer === blocks[i]))
  stage.tune(null, 1.5)
  assert.equal(queue.silenced, 1)
  assert.ok(queue.clips.every(({ buffer }, i) => buffer === blocks[i]))
  assert.ok(Math.abs(heard(join(queue.clips), 1.5) - 660) < 1)
})

test('a new speed processes queued sound again, first what plays next', (t) => {
  const { queue, stage, feed, ready, timers } = setup(t)
  feed(48)
  // The playhead has moved past the first ten blocks.
  queue.clips.splice(0, 10)
  const { timestamp } = queue.clips[0]
  stage.tune(0, 1.5)
  assert.equal(queue.clips[0].timestamp, timestamp)
  assert.ok(stage.behind)
  const urgent = queue.sound_span()
  assert.ok(urgent > 0.2 && urgent < 0.35, `Processed ${urgent} s at once`)
  assert.equal(ready(), 0)
  // The reader delivers a block that was already on its way.
  feed(1)
  for (let i = 0; i < 48 && stage.behind; i++) timers.tick(1)
  assert.equal(ready(), 1)
  stage.finish()
  const samples = join(queue.clips)
  assert.equal(samples.length, 39 * LENGTH)
  assert.ok(Math.abs(heard(samples, 1.5) - 440) < 1)

  // A second change starts from the same recording, not from its result.
  stage.tune(0, 0.5)
  while (stage.behind) timers.tick(1)
  assert.equal(queue.clips[0].timestamp, timestamp)
  assert.equal(join(queue.clips).length, 39 * LENGTH)
  assert.ok(Math.abs(heard(join(queue.clips), 0.5) - 440) < 1)
})

test('a hidden page processes the queue at once', (t) => {
  const { stage, feed } = setup(t)
  feed(48)
  document.hidden = true
  stage.tune(0, 2)
  assert.equal(stage.behind, false)
})

test('a long file keeps only the sound that is still ahead', (t) => {
  const { queue, stage, feed } = setup(t)
  for (let i = 0; i < 40; i++) {
    feed(24)
    queue.clips.splice(0, queue.clips.length - 24)
  }
  assert.ok(stage.blocks.length <= 128)
  const { timestamp } = queue.clips[0]
  stage.tune(0, 1.25)
  assert.equal(queue.clips[0].timestamp, timestamp)
})

test('unsupported layouts play at the linked pitch instead of failing', (t) => {
  const { queue, feed } = setup(t, { speed: 1.5, channels: 10 })
  feed(3)
  assert.equal(queue.clips.length, 3)
})

test('a replaced voice fades as its successor starts on the same clock', () => {
  const started = []
  const voices = []
  const context = {
    currentTime: 5,
    sampleRate: RATE,
    createGain() {
      const events = []
      const gain = {
        setValueAtTime: (value, at) => events.push([value, at]),
        setTargetAtTime: (value, at) => events.push([value, at]),
      }
      voices.push(events)
      return { gain, connect() {} }
    },
    createBufferSource: () => ({
      playbackRate: {},
      connect() {},
      start: (when, trim) => started.push({ when, trim }),
      stop: (at) => started.push({ stopped: at }),
    }),
  }
  const player = new Voices(context, () => ({}))
  const buffer = { duration: 1, sampleRate: RATE }
  const first = player.start(buffer, 5, 0, 1)
  assert.deepEqual(started, [{ when: 5, trim: 0 }])
  assert.deepEqual(voices, [[]])
  player.replace(() => {
    first.stop()
    player.start(buffer, 5, 0.25, 2)
    // Nothing of this clip is left once the new voice begins.
    player.start({ duration: 0.03, sampleRate: RATE }, 5, 0, 2).stop()
  })
  const [, { stopped }, { when, trim }] = started
  assert.equal(started.length, 3)
  assert.ok(when > 5 && stopped > when)
  assert.ok(Math.abs(trim - (0.25 + (when - 5) * 2)) < 1e-9)
  assert.deepEqual(voices[0], [[0, when]])
  assert.deepEqual(voices[1], [
    [0, 0],
    [1, when],
  ])
  first.stop()
  assert.deepEqual(started.at(-1), { stopped: 0 })
})
