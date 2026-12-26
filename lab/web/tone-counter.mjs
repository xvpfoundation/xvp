// Runs in AudioWorkletGlobalScope. Keep the module self-contained so the
// lab can install this exact processor in the player and in deterministic tests.
export function registerToneCounter(scope) {
  class ToneCounter extends scope.AudioWorkletProcessor {
    constructor() {
      super()
      this.first = -1
      this.last = -1
      this.samples = 0
      this.changes = 0
      this.port.onmessage = () =>
        this.port.postMessage({ end: true, active: this.first >= 0, clockChanges: this.changes })
    }
    finish() {
      this.port.postMessage({ start: this.timestamp, samples: this.last + 1 - this.first })
      this.first = -1
    }
    process(inputs, outputs) {
      // A host can repeat a block timestamp and then jump ahead. Use that
      // clock only to align onsets to the picture. Measure silence and width
      // from delivered samples, including quanta with no connected input.
      const channel = inputs[0]?.[0]
      const count = outputs[0][0].length
      const now = scope.currentFrame
      if (this.next !== undefined && this.next !== now) this.changes++
      this.next = now + count
      const gap = scope.sampleRate * 0.005
      if (channel) {
        for (let i = 0; i < channel.length; i++) {
          if (Math.abs(channel[i]) <= 0.02) continue
          const index = this.samples + i
          if (this.first >= 0 && index - this.last > gap) this.finish()
          if (this.first < 0) {
            this.timestamp = now + i
            this.first = index
          }
          this.last = index
        }
      }
      this.samples += count
      if (this.first >= 0 && this.samples - 1 - this.last > gap) this.finish()
      return true
    }
  }
  scope.registerProcessor('xvp-tones', ToneCounter)
}

export async function observeTones(page) {
  await page.evaluate(install, '(' + registerToneCounter.toString() + ')(globalThis)')
}

async function install(source) {
  // Rendering callbacks can miss an entire sound or see two separated
  // fragments as one. Count samples on the audio thread, before the muted sink.
  const meter = window.meter
  const audio = []
  const widths = []
  const url = URL.createObjectURL(new Blob([source], { type: 'application/javascript' }))
  try {
    await meter.context.audioWorklet.addModule(url)
  } finally {
    URL.revokeObjectURL(url)
  }
  const node = new AudioWorkletNode(meter.context, 'xvp-tones')
  const scale = 1000 / meter.context.sampleRate
  let finish
  const flushed = new Promise((resolve) => {
    finish = resolve
  })
  let clockChanges = 0
  let broken = false
  node.onprocessorerror = () => {
    broken = true
    finish(false)
  }
  node.port.onmessage = ({ data }) => {
    if (data.end) {
      clockChanges = data.clockChanges
      return finish(!data.active)
    }
    audio.push(data.start * scale)
    widths.push(data.samples * scale)
  }
  meter.connect(node)
  node.connect(meter.context.destination)

  window.finishTones = async () => {
    // All earlier pulses must be delivered on this port before the flush.
    const timer = setTimeout(() => finish(false), 2000)
    try {
      node.port.postMessage('flush')
      if (!(await flushed) || broken) throw Error('Incomplete audio sample trace')
      return { audio, widths, clockChanges, sampleRate: meter.context.sampleRate }
    } finally {
      clearTimeout(timer)
      meter.disconnect(node)
      node.disconnect()
      node.port.close()
    }
  }
}
