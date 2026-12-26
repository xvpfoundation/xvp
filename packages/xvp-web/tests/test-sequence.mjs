import { preparePrograms, verifyJoin, stopSamples } from './sequence-probe.js'
import { installMeters } from './tone-probe.js'

export async function checkSequence(page) {
  await page.evaluate(() => {
    // Capture only XVP's synthetic samples. No sound reaches the device.
    const schedule = AudioBufferSourceNode.prototype.start
    window.blocks = []
    AudioBufferSourceNode.prototype.start = function (when, offset) {
      const rate = this.context.sampleRate
      window.blocks.push([
        when * rate,
        this.buffer.length,
        offset * rate,
        this.context.currentTime * rate,
      ])
      if (window.blocks.length === 1 && window.submissionDelay) {
        const end = performance.now() + window.submissionDelay
        while (performance.now() < end) {
          // Hold the first command after reading the audio clock.
        }
      }
      return schedule.call(this, when, offset)
    }
  })
  await page.evaluate(installMeters)
  await page.evaluate(preparePrograms)
  for (const [index, delay] of [
    [0, 0],
    [1, 0],
    [0, 30],
    [1, 30],
  ]) {
    await page.evaluate(
      async ([i, stall]) => {
        const program = window.programs[i]
        await window.player.queue.replace([{ source: program.source, protocol: 'file' }])
        window.record = []
        window.blocks = []
        window.submissionDelay = stall
      },
      [index, delay],
    )
    await page.click('#play')
    await page.waitForFunction(() => window.player.playback.state === 'ended', null, {
      timeout: 5000,
    })
    await page.evaluate(() => new Promise((resolve) => setTimeout(resolve, 80)))
    const frames = await page.evaluate(verifyJoin, index)
    console.log(
      'Passed preloaded sequence',
      index ? 'linear fade' : 'gapless join',
      frames,
      'stereo sample frames',
      delay,
      'ms first submission delay',
    )
  }
  await page.evaluate(stopSamples)
}
