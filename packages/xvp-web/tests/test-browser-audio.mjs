import { execFileSync } from 'node:child_process'

// Use a generated AAC control. Tap the native element in this test only,
// behind a permanently muted gain. Never route a user's media through a meter.
export function audioMp4() {
  return execFileSync(
    'ffmpeg',
    [
      '-v',
      'error',
      '-f',
      'lavfi',
      '-i',
      'sine=frequency=750:sample_rate=48000:duration=4',
      '-ac',
      '2',
      '-c:a',
      'aac',
      '-b:a',
      '128k',
      '-movflags',
      'empty_moov+frag_keyframe',
      '-f',
      'mp4',
      '-',
    ],
    { timeout: 10000 },
  )
}

export async function checkBrowserAudio(page) {
  const hz = await page.evaluate(async (data) => {
    const p = window.player
    const options = { output: 'browser' }
    const source = new Blob([data], { type: 'audio/mp4' })
    const ctx = new AudioContext()
    const until = async (test, stage) => {
      const start = performance.now()
      while (!test()) {
        if (p.playback.state === 'error' || performance.now() - start > 4500)
          throw Error(stage + ' ' + p.playback.state + ' ' + p.playback.currentTime)
        await new Promise((resolve) => setTimeout(resolve, 16))
      }
    }
    try {
      await ctx.resume()
      const wrong = new Blob([data], { type: 'video/mp4' })
      let rejected = false
      try {
        await p.open(wrong, { protocol: 'file', ...options })
      } catch {
        rejected = p.playback.state === 'error' && !p.playback.retries
      }
      if (!rejected) throw Error('Accepted audio-only data as video')
      await p.queue.replace([{ source, options }])
      const video = document.querySelector('video')
      if (
        !p.playback.audioOnly ||
        p.playback.decoder !== 'Browser file' ||
        video.videoWidth ||
        !video.paused
      )
        throw Error('Expected native audio')
      const analyser = ctx.createAnalyser()
      analyser.fftSize = 4096
      const mute = ctx.createGain()
      mute.gain.value = 0
      ctx.createMediaElementSource(video).connect(analyser).connect(mute).connect(ctx.destination)
      p.play()
      const spectrum = new Float32Array(analyser.frequencyBinCount)
      let peak
      await until(() => {
        analyser.getFloatFrequencyData(spectrum)
        const db = Math.max(...spectrum)
        peak = (spectrum.indexOf(db) * ctx.sampleRate) / analyser.fftSize
        return p.playback.currentTime > 0.4 && db > -50 && Math.abs(peak - 750) <= 15
      }, 'AAC tone')
      p.pause()
      p.seek(2.5)
      await until(
        () => !video.seeking && Math.abs(p.playback.currentTime - 2.5) < 0.03,
        'native seek',
      )
      await p.output.useManaged()
      await until(
        () => p.playback.state === 'paused' && Math.abs(p.playback.currentTime - 2.5) < 0.03,
        'managed seek',
      )
      if (
        !p.playback.audioOnly ||
        p.playback.decoder === 'Browser file' ||
        video.isConnected ||
        video.hasAttribute('src')
      )
        throw Error('Native audio was not retired')
      return peak
    } finally {
      await ctx.close()
    }
  }, new Uint8Array(audioMp4()))
  console.log('Passed native audio, measured Hz, paused seek and managed handoff', hz)
}
