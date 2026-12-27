import test from 'node:test'
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import initFiles, { Transport, OutputQueue } from '../generated/files.js'
import init, { StreamSession, StreamAction } from '../generated/xvp.js'

await init({ module_or_path: await readFile('packages/xvp-web/generated/xvp_bg.wasm') })
await initFiles({ module_or_path: await readFile('packages/xvp-web/generated/files_bg.wasm') })

function device() {
  const drawn = [],
    closed = [],
    scheduled = [],
    stopped = []
  return {
    drawn,
    closed,
    scheduled,
    stopped,
    picture(id) {
      return {
        id,
        close() {
          closed.push(id)
        },
      }
    },
    draw(frame) {
      drawn.push(frame.id)
    },
    schedule(buffer, when, trim) {
      scheduled.push([buffer.id, when, trim])
      return {
        stop() {
          stopped.push(buffer.id)
        },
      }
    },
  }
}

test('the compiled queue owns frames and schedules audio against one clock', () => {
  const clock = new Transport(600)
  const output = device()
  const old = new OutputQueue(clock.seek(30), 30, 0)
  old.picture(30e6, output.picture('stale'))
  const queue = new OutputQueue(clock.seek(40), 40, 2)
  assert.deepEqual([...old.buffered(clock, 3)], [])
  assert.deepEqual([...queue.buffered(clock, 3)], [])
  assert.equal(queue.start(), 42)
  clock.toggle(3)
  old.refresh(clock, 3, true, output)
  assert.equal(clock.state(), 'loading')
  old.free()
  assert.deepEqual(output.closed, ['stale'])
  for (const time of [41, 42, 43, 44]) queue.picture(time * 1e6, output.picture(time))
  queue.sound(41.75e6, 1, { id: 'leading' })
  queue.sound(42.25e6, 1, { id: 'next' })
  queue.finish_audio()
  queue.refresh(clock, 3, true, output)
  assert.deepEqual([...queue.buffered(clock, 3)], [40, 42])
  assert.deepEqual(output.drawn, [42])
  assert.deepEqual(output.closed, ['stale', 41, 42])
  assert.deepEqual(output.scheduled, [
    ['leading', 3, 0.25],
    ['next', 3.25, 0],
  ])
  queue.refresh(clock, 4, true, output)
  assert.deepEqual([...queue.buffered(clock, 4)], [41, 42])
  assert.deepEqual(output.drawn, [42, 43])
  clock.toggle(4)
  queue.silence()
  assert.deepEqual(output.stopped, ['leading', 'next'])
  assert.equal(clock.position(7), 41)
  queue.free()
  assert.deepEqual(output.closed, ['stale', 41, 42, 43, 44])
  clock.free()
})

test('editing a section preserves earlier sound and a retired seek cannot change the limit', () => {
  const clock = Transport.audio_file(6)
  const queue = new OutputQueue(clock.seek(1), 1, 0)
  const output = device()
  queue.finish_video()
  for (const id of [1, 1.25, 1.5, 1.75, 2]) queue.sound(id * 1e6, 0.25, { id })
  queue.finish_audio()
  clock.toggle(10)
  queue.refresh(clock, 10, true, output)
  assert.deepEqual(
    output.scheduled.map(([id]) => id),
    [1, 1.25, 1.5, 1.75],
  )
  queue.set_audio_end(clock, 1.625)
  assert.deepEqual(output.stopped, [1.5, 1.75])
  assert.equal(clock.audio_stop(10.125), 10.625)
  queue.refresh(clock, 10.125, true, output)
  assert.deepEqual(output.scheduled.slice(4), [[1.5, 10.5, 0]])
  queue.set_audio_end(clock, 1.625)
  assert.deepEqual(output.stopped, [1.5, 1.75])
  queue.set_audio_end(clock, undefined)
  assert.deepEqual(output.stopped, [1.5, 1.75, 1.5])
  assert.equal(clock.audio_stop(10.125), 15)
  queue.refresh(clock, 10.125, true, output)
  assert.deepEqual(output.scheduled.slice(5), [
    [1.5, 10.5, 0],
    [1.75, 10.75, 0],
  ])
  clock.seek(2)
  queue.set_audio_end(clock, 1.25)
  assert.equal(clock.audio_stop(20), 24)
  queue.free()
  assert.equal(output.stopped.length, output.scheduled.length)
  clock.free()
})

test('Web Audio keeps the exact trim, clock and stop time through the submission interval', () => {
  for (const video of [false, true]) {
    const clock = Transport.web_audio_file(6, video)
    const queue = new OutputQueue(clock.seek(1), 1, 0)
    const output = device()
    if (video) for (const at of [1, 1.25, 1.5, 1.75, 2]) queue.picture(at * 1e6, output.picture(at))
    queue.finish_video()
    queue.sound(0.75e6, 0.5, { id: 0.75 })
    for (const id of [1.25, 1.5, 1.75, 2]) queue.sound(id * 1e6, 0.25, { id })
    queue.finish_audio()
    clock.toggle(10)
    queue.refresh(clock, 10, true, output)
    assert.deepEqual(output.scheduled, [
      [0.75, 10.01, 0.25],
      [1.25, 10.26, 0],
      [1.5, 10.51, 0],
      [1.75, 10.76, 0],
    ])
    assert.equal(clock.position(10.005), 1)
    assert.equal(clock.position(10.01), 1)
    assert.equal(clock.position(10.125), 1.115)
    queue.set_audio_end(clock, 1.625)
    assert.deepEqual(output.stopped, [1.5, 1.75])
    assert.equal(clock.audio_stop(10.125), 10.635)
    queue.refresh(clock, 10.125, true, output)
    assert.deepEqual(output.scheduled.slice(4), [[1.5, 10.51, 0]])
    queue.set_audio_end(clock, undefined)
    assert.equal(clock.audio_stop(10.125), 15.01)
    clock.seek(2)
    queue.set_audio_end(clock, 1.25)
    assert.equal(clock.audio_stop(20), 24.01)
    queue.free()
    assert.equal(output.stopped.length, output.scheduled.length)
    clock.free()
  }
})

test('a prepared program keeps trim, end and position on the same delayed anchor', () => {
  const clock = Transport.web_audio_sequence(2)
  const queue = new OutputQueue(clock.seek(1), 1, 0)
  const output = device()
  queue.finish_video()
  queue.sound(0.75e6, 0.5, { id: 0.75 })
  queue.sound(1.25e6, 0.75, { id: 1.25 })
  queue.finish_audio()
  clock.toggle(10)
  queue.refresh(clock, 10, true, output)
  assert.deepEqual(output.scheduled, [
    [0.75, 10.05, 0.25],
    [1.25, 10.3, 0],
  ])
  assert.equal(clock.position(10.03), 1)
  assert.equal(clock.position(10.15), 1.1)
  assert.equal(clock.audio_stop(10.15), 11.05)
  queue.free()
  clock.free()
})

test('buffered audio-only intervals retain gaps and stop at the finite duration', () => {
  const clock = Transport.audio_file(6)
  const queue = new OutputQueue(clock.seek(3), 3, 10)
  queue.finish_video()
  queue.sound(12.5e6, 1, {})
  queue.sound(14e6, 3, {})
  queue.finish_audio()
  const snapshot = queue.buffered(clock, 0)
  assert.deepEqual([...snapshot], [3, 3.5, 4, 6])
  clock.seek(5)
  assert.deepEqual([...queue.buffered(clock, 0)], [])
  assert.deepEqual([...snapshot], [3, 3.5, 4, 6])
  queue.free()
  clock.free()
})

test('60 Hz refreshes keep pace across every phase of a block-based audio clock', () => {
  // The audio device reports time in 256-sample blocks at 48 kHz. A refresh
  // spans 800 samples, so the two clocks realign every eight frames.
  for (let phase = 0; phase < 256; phase += 32) {
    const clock = new Transport(61)
    const queue = new OutputQueue(clock.seek(0), 0, 0)
    const output = device()
    const push = (i) => queue.picture(Math.round((i * 1e6) / 60), output.picture(i))
    push(0)
    push(1)
    queue.finish_audio()
    clock.toggle(0)
    queue.refresh(clock, 0, true, output)
    for (let i = 1; i < 3600; i++) {
      push(i + 1)
      const now = (Math.floor((i * 800 + phase) / 256) * 256) / 48000
      assert.equal(queue.refresh(clock, now, true, output), 0)
      assert.equal(output.drawn.at(-1), i)
    }
    push(3601)
    push(3602)
    assert.equal(queue.refresh(clock, 60.02, true, output), 1)
    assert.equal(output.drawn.at(-1), 3601)
    queue.free()
    assert.equal(output.closed.length, 3603)
    clock.free()
  }
})

test('submission lead and block rounding do not drop the second or third picture', () => {
  for (let phase = 0; phase < 256; phase += 16) {
    const clock = Transport.web_audio_file(6, true)
    const queue = new OutputQueue(clock.seek(0), 0, 0)
    const output = device()
    queue.sound(0, 6, { id: 0 })
    queue.finish_audio()
    let next = 0
    clock.toggle(0)
    for (let i = 0; i < 120; i++) {
      while (queue.video_room()) {
        queue.picture(Math.round((next * 1e6) / 60), output.picture(next++))
      }
      const now = (Math.floor((i * 800 + phase) / 256) * 256) / 48000
      const wall = (i * 1000) / 60
      const drops = queue.refresh(clock, now, true, output, wall, wall, 0.024)
      assert.equal(drops, 0, JSON.stringify({ phase, i, now, frames: output.drawn.slice(-6) }))
    }
    assert.deepEqual(
      output.drawn,
      Array.from({ length: output.drawn.length }, (_, i) => i),
    )
    assert.ok(output.drawn.length >= 118)
    queue.free()
    clock.free()
  }
})

test('a changing refresh rate preserves a 24 fps picture sequence', () => {
  const clock = new Transport(30)
  const queue = new OutputQueue(clock.seek(0), 0, 0)
  const output = device()
  queue.finish_audio()
  clock.toggle(0)
  let time = 0,
    next = 0
  for (const hz of [60, 120, 60, 50, 24, 120, 50, 60]) {
    for (let n = 0; n < hz; n++) {
      while (queue.video_room()) {
        queue.picture(Math.round((next * 1e6) / 24), output.picture(next++))
      }
      const missed = queue.refresh(
        clock,
        time,
        true,
        output,
        Math.round(time * 1000),
        time * 1000,
        0,
      )
      assert.equal(missed, 0, JSON.stringify({ hz, n, time, frames: output.drawn.slice(-6) }))
      if (n > 8) assert.ok(Math.abs(1000 / clock.refresh_hz() - 1000 / hz) < 1)
      time += 1 / hz
    }
  }
  assert.deepEqual(
    output.drawn,
    Array.from({ length: output.drawn.length }, (_, i) => i),
  )
  assert.ok(Math.abs(output.drawn.length - 192) <= 1)
  assert.equal(queue.content_fps(), 24)
  queue.picture(Math.round((next * 1e6) / 24) + 5000, output.picture(next))
  assert.equal(queue.content_fps(), undefined)
  queue.free()
  clock.free()
})

test('one missed callback still costs one frame at matched rates', () => {
  for (const hz of [24, 50, 60, 120]) {
    const clock = new Transport(30)
    const queue = new OutputQueue(clock.seek(0), 0, 0)
    const output = device()
    queue.finish_audio()
    clock.toggle(0)
    let next = 0
    for (let n = 0; n < 128; n++) {
      if (n === 64) continue
      while (queue.video_room()) {
        queue.picture(Math.round((next * 1e6) / hz), output.picture(next++))
      }
      const t = n / hz
      const drops = queue.refresh(clock, t, true, output, t * 1000, t * 1000, 0)
      assert.equal(
        drops,
        Number(n === 65),
        JSON.stringify({ hz, n, frames: output.drawn.slice(-6) }),
      )
      assert.equal(output.drawn.at(-1), n)
    }
    queue.free()
    clock.free()
  }
})

test('output failures still release every retained frame', () => {
  const clock = new Transport(4)
  const queue = new OutputQueue(clock.seek(0), 0, 0)
  const output = device()
  output.draw = () => {
    throw new Error('device lost')
  }
  queue.picture(0, output.picture(0))
  queue.picture(1e6, output.picture(1))
  queue.finish_audio()
  assert.throws(() => queue.refresh(clock, 0, true, output), /device lost/)
  queue.free()
  assert.deepEqual(output.closed, [0, 1])
  clock.free()
})

test('WASM reconnect backoff resets only after progress and preserves the cap', () => {
  const session = new StreamSession()
  session.set_live(true)
  session.loaded(0)
  assert.equal(session.toggle(0), StreamAction.Play)
  assert.equal(session.interrupted(0), StreamAction.Wait)
  assert.equal(session.delay_ms(), 1000)
  assert.equal(session.retry(1000), StreamAction.Open)
  session.loaded(1000)
  assert.equal(session.playing(1000, 0), true)
  for (let second = 1; second <= 11; second++)
    assert.equal(session.stalled(1000 + second * 1000, second), false)
  for (const [now, delay] of [
    [12000, 1000],
    [13000, 2000],
    [15000, 4000],
    [19000, 8000],
  ]) {
    assert.equal(session.interrupted(now), StreamAction.Wait)
    assert.equal(session.delay_ms(), delay)
    assert.equal(session.retry(now + delay), StreamAction.Open)
    session.loaded(now + delay)
  }
  assert.equal(session.attempts(), 5)
  assert.equal(session.interrupted(600999), StreamAction.Exhausted)
  session.free()
})
