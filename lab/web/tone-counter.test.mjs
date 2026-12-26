import assert from 'node:assert/strict'
import test from 'node:test'
import { registerToneCounter } from './tone-counter.mjs'

function render(blocks) {
  const events = []
  let processor
  const scope = {
    sampleRate: 48000,
    AudioWorkletProcessor: class {
      port = { postMessage: (event) => events.push(event) }
    },
    registerProcessor(name, Processor) {
      assert.equal(name, 'xvp-tones')
      processor = new Processor()
    },
  }
  registerToneCounter(scope)
  for (const [at, samples, loud] of blocks) {
    scope.currentFrame = at
    const input = loud === null ? [] : [new Float32Array(samples).fill(loud ? 0.1 : 0)]
    assert.equal(processor.process([input], [[new Float32Array(samples)]]), true)
  }
  processor.port.onmessage()
  return events
}

test('repeated clock stamps followed by a 256-frame jump cannot split continuous samples', () => {
  assert.deepEqual(
    render([
      [100, 128, true],
      [100, 128, true],
      [100, 128, true],
      [484, 128, true],
      [612, 256, false],
    ]),
    [
      { start: 100, samples: 512 },
      { end: true, active: false, clockChanges: 3 },
    ],
  )
})

test('two silent 128-frame quanta split a tone even if the host clock repeats', () => {
  for (const silence of [false, null]) {
    assert.deepEqual(
      render([
        [0, 128, true],
        [0, 128, silence],
        [0, 128, silence],
        [384, 128, true],
        [512, 512, false],
      ]),
      [
        { start: 0, samples: 128 },
        { start: 384, samples: 128 },
        { end: true, active: false, clockChanges: 3 },
      ],
    )
  }
})

test('an unfinished tone is visible to the flush handshake', () => {
  assert.deepEqual(
    render([
      [0, 64, true],
      [64, 128, false],
    ]),
    [{ end: true, active: true, clockChanges: 0 }],
  )
})
