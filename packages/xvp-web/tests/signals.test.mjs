import assert from 'node:assert/strict'
import { test } from 'node:test'
import { abortable, anySignal, Silence } from '../src/signals.ts'

const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms))

test('a slow response outlives the limit while it keeps sending', async () => {
  const silence = new Silence(120)
  for (let i = 0; i < 8; i++) {
    await wait(40)
    silence.heard()
  }
  assert.equal(silence.signal.aborted, false)
  await wait(240)
  assert.equal(silence.signal.reason.name, 'TimeoutError')
})

test('a reader that rests is not a silent server', async () => {
  const silence = new Silence(60)
  silence.rest()
  await wait(150)
  assert.equal(silence.signal.aborted, false)
  silence.heard()
  await wait(150)
  assert.equal(silence.signal.aborted, true)
})

test('a wait ends with its signal even if the task ignores it', async () => {
  const stop = new AbortController()
  const task = abortable(new Promise(() => {}), stop.signal)
  stop.abort(new Error('stopped'))
  await assert.rejects(task, /stopped/)
  assert.equal(await abortable(4, new AbortController().signal), 4)
})

test('a caller without a signal leaves the others in charge', () => {
  const stop = new AbortController()
  const signal = anySignal([undefined, stop.signal])
  assert.equal(signal.aborted, false)
  stop.abort(new Error('stopped'))
  assert.equal(signal.reason.message, 'stopped')
})
