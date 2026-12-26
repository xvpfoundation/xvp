import { installMeters } from './tone-probe.js'

// The first HRTF render can be silent while the engine loads its filters.
// Count empty output quanta through an active switch on a continuous tone.
export async function checkSpatialStart(page) {
  await page.evaluate(installMeters)
  await page.evaluate(async () => {
    const p = window.player
    await p.open(window.wave(2), { protocol: 'file' })
    const audio = window.output.context
    const url = URL.createObjectURL(
      new Blob(
        [
          `
      registerProcessor('energy', class extends AudioWorkletProcessor {
        process([planes]) {
          let peak = 0
          for (const plane of planes) for (const sample of plane)
            peak = Math.max(peak, Math.abs(sample))
          this.port.postMessage([currentTime, peak])
          return true
        }
      })
    `,
        ],
        { type: 'text/javascript' },
      ),
    )
    try {
      await audio.audioWorklet.addModule(url)
    } finally {
      URL.revokeObjectURL(url)
    }
    const node = new AudioWorkletNode(audio, 'energy')
    window.output.connect(node)
    node.connect(audio.destination)
    window.energy = []
    node.port.onmessage = ({ data }) => {
      if (window.energy.length < 4096) window.energy.push(data)
    }
    window.objects = [{ channel: 1, x: -1, y: 0, z: 0, gain: 1 }]
    p.sound.setSpatial({ objects: window.objects })
  })
  await page.click('#play')
  await page.waitForFunction(() => window.player.playback.currentTime > 0.25, null, {
    timeout: 5000,
  })
  const start = await page.evaluate(() => {
    const at = window.output.context.currentTime
    window.player.sound.setSpatial({ model: 'HRTF', objects: window.objects })
    return at
  })
  await page.waitForFunction((t) => window.energy.at(-1)?.[0] > t + 0.6, start, { timeout: 3000 })
  const result = await page.evaluate((t) => {
    if (window.player.sound.spatialModel !== 'HRTF') throw Error('Binaural switch did not finish')
    const rows = window.energy.filter(([time]) => time >= t - 0.1 && time < t + 0.6)
    const silent = rows.filter(([, peak]) => !(peak > 0.001))
    return {
      count: rows.length,
      silent: silent.length,
      first: silent[0]?.[0] - t,
      last: silent.at(-1)?.[0] - t,
    }
  }, start)
  if (result.count < 2 || result.silent)
    throw Error('Empty spatial audio quanta ' + JSON.stringify(result))
  await page.evaluate(async () => {
    const p = window.player
    const read = AnalyserNode.prototype.getFloatTimeDomainData
    AnalyserNode.prototype.getFloatTimeDomainData = function (samples) {
      if (this.fftSize === 256) return samples.fill(0)
      return read.call(this, samples)
    }
    try {
      const scene = { model: 'HRTF', objects: window.objects }
      p.sound.setSpatial(null)
      p.sound.setSpatial(scene)
      await window.signal('filters pending', [0, 1], [0, 0])
      if (p.sound.spatialModel !== 'equalpower') throw Error('Premature binaural output')
      p.sound.setSpatial(null)
      await window.signal('cancelled filters', [1, 0], [0, 1])
      if (p.sound.spatialModel !== undefined) throw Error('Warm-up survived reset')
      p.sound.setSpatial(scene)
      const now = window.output.context.currentTime
      const end = performance.now() + 4000
      while (window.output.context.currentTime < now + 2.1) {
        if (performance.now() > end) throw Error('Stalled warm-up test')
        await new Promise((resolve) => setTimeout(resolve, 30))
      }
      await window.signal('filters unavailable', [0, 1], [0, 0])
      if (p.sound.spatialModel !== 'equalpower') throw Error('No fallback')
    } finally {
      AnalyserNode.prototype.getFloatTimeDomainData = read
      p.pause()
      p.sound.setSpatial(null)
    }
  })
  console.log('Passed HRTF switch without silent blocks', result.count)
}
