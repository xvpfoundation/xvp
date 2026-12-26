import assert from 'node:assert/strict'
import test from 'node:test'
import { playbackError, XvpError } from '../src/errors.ts'
import { Events } from '../src/events.ts'

const base = { state: 'paused', currentTime: 0, duration: 10, activeCues: [] }

test('events report changes, the first state is none', (t) => {
  t.mock.timers.enable({ apis: ['Date'] })
  let now = 0
  t.mock.method(performance, 'now', () => now)
  const events = new Events()
  const log = []
  for (const type of ['statechange', 'timeupdate', 'durationchange', 'cuechange', 'ended', 'error'])
    events.on(type, (event) => log.push([type, event]))
  events.begin(base)
  events.observe(base)
  assert.deepEqual(log, [])
  events.observe({ ...base, state: 'playing' })
  assert.deepEqual(log.splice(0), [['statechange', { state: 'playing', previous: 'paused' }]])
  // Sixty pictures a second are four time updates.
  for (let i = 1; i <= 60; i++) {
    now = (i * 1000) / 60
    events.observe({ ...base, state: 'playing', currentTime: now / 1000 })
  }
  assert.equal(log.splice(0).length, 4)
  // A pause tells the exact time, however recent the last update.
  const cues = [{ start: 0, end: 2, text: 'A' }]
  events.observe({ ...base, currentTime: 1.01, activeCues: cues })
  assert.deepEqual(
    log.splice(0).map(([type]) => type),
    ['cuechange', 'timeupdate', 'statechange'],
  )
  events.observe({ ...base, currentTime: 1.01, activeCues: cues })
  assert.deepEqual(log, [])
  // Two sources can fail without another state between them.
  const failures = ['network', 'http'].map((code) => new XvpError(code, code))
  for (const error of failures) events.observe({ ...base, state: 'error', error })
  assert.deepEqual(
    log.filter(([type]) => type === 'error').map(([, error]) => error),
    failures,
  )
})

test('a time that stands still is worth a look as rarely as one that moves', (t) => {
  let now = 0
  t.mock.method(performance, 'now', () => now)
  const events = new Events()
  assert.equal(events.due, Infinity)
  events.on('timeupdate', () => {})
  events.begin(base)
  const look = (time, currentTime) => {
    now = time
    events.observe({ ...base, currentTime })
    return events.due
  }
  assert.equal(look(1000, 1), 1250)
  // A look for another reason leaves the next one where it was.
  assert.equal(look(1100, 1.1), 1250)
  assert.equal(look(1250, 1.1), 1500)
  assert.equal(look(1500, 1.1), 1750)
  assert.equal(look(1750, 1.1), 2000)
})

test('listeners leave on request, after one event and with their signal', () => {
  const events = new Events()
  const calls = []
  const controller = new AbortController()
  const remove = events.on('volumechange', () => calls.push('removed'))
  events.on('volumechange', () => calls.push('once'), { once: true })
  events.on('volumechange', () => calls.push('signal'), { signal: controller.signal })
  const tell = () => events.emit('volumechange', { volume: 1, muted: false })
  tell()
  remove()
  tell()
  controller.abort()
  tell()
  assert.deepEqual(calls, ['removed', 'once', 'signal', 'signal'])
  assert.equal(events.active, false)
  events.on('volumechange', () => calls.push('late'), { signal: controller.signal })
  assert.equal(events.active, false)
  assert.throws(() => events.on('volumechange'), TypeError)
})

test('one failing listener leaves the others alone', () => {
  const events = new Events()
  const errors = []
  globalThis.reportError = (error) => errors.push(error)
  let calls = 0
  events.on('ended', () => {
    throw new Error('host')
  })
  events.on('ended', () => calls++)
  events.emit('ended', { currentTime: 1 })
  delete globalThis.reportError
  assert.deepEqual([calls, errors.length], [1, 1])
})

test('failures get a stable code', () => {
  const cases = [
    [Object.assign(new Error('Denied.'), { status: 403 }), 'http', 403],
    [new TypeError('Failed to fetch'), 'network'],
    [Object.assign(new Error('Lost.'), { lost: true }), 'network'],
    [new DOMException('Slow.', 'TimeoutError'), 'timeout'],
    [new DOMException('No.', 'NotSupportedError'), 'unsupported'],
    ['No supported DASH video.', 'unsupported'],
    [new Error('Invalid HLS header.'), 'media'],
    [undefined, 'media'],
  ]
  for (const [reason, code, status] of cases) {
    const error = playbackError(reason)
    assert.ok(error instanceof XvpError && error instanceof Error)
    assert.deepEqual([error.name, error.code, error.status], ['XvpError', code, status])
    assert.ok(error.message)
    assert.equal(playbackError(error), error)
  }
  const stop = new DOMException('Stop.', 'AbortError')
  assert.equal(playbackError(stop), stop)
})
