import assert from 'node:assert/strict'

// Standalone page in the packed consumer. Keep browser codecs and playback
// real, then deliberately reorder a play rejection and inject a decoder error.
export async function checkBrowserFile(page) {
  const unexpected = []
  page.on('request', (request) => {
    if (new URL(request.url()).pathname.startsWith('/missing')) unexpected.push(request.url())
  })
  await page.evaluate(() => {
    const input = document.createElement('input')
    input.type = 'file'
    document.body.append(input)
  })
  await page.locator('input').setInputFiles('samples/night-signal.mp4')
  const result = await page.evaluate(async () => {
    const stage = document.getElementById('stage')
    const file = document.querySelector('input').files[0]
    const options = { output: 'browser' }
    const opened = new Set()
    const originalCreate = URL.createObjectURL
    const originalRevoke = URL.revokeObjectURL
    URL.createObjectURL = (object) => {
      const url = originalCreate(object)
      if (object instanceof Blob) opened.add(url)
      return url
    }
    URL.revokeObjectURL = (url) => {
      opened.delete(url)
      originalRevoke(url)
    }
    await window.player.shutdown()
    const originalAudio = window.AudioContext
    const devices = []
    window.AudioContext = class extends originalAudio {
      constructor(...args) {
        super(...args)
        devices.push(this)
      }
    }
    const p = await window.createPlayer(stage)
    p.volume = 0
    const open = () => p.open(file, { protocol: 'file', ...options })
    const check = (v, name) => {
      if (!v) throw Error(name + ' (' + p.playback.state + ' ' + p.playback.message + ')')
    }
    const until = async (fn, name) => {
      const limit = performance.now() + 4000
      while (!fn()) {
        check(performance.now() < limit, name)
        await new Promise(requestAnimationFrame)
      }
    }
    const rejects = async (fn, type) => {
      try {
        await fn()
      } catch (e) {
        check(e.name === type, 'expected ' + type + ', received ' + e.message)
        return
      }
      throw Error('Expected ' + type)
    }
    try {
      await rejects(() => p.output.useManaged(), 'Error')
      await open()
      check(
        p.playback.decoder === 'Browser file' && p.playback.state === 'paused' && !p.playback.live,
        'initial',
      )
      const video = stage.querySelector('video')
      check(video.videoWidth > 0 && video.paused && opened.size === 1, 'preview')
      for (const source of [
        location.origin + '/missing',
        new Blob(['short'], { type: 'video/mp4' }),
        new Blob([file], { type: 'application/octet-stream' }),
        {
          size: 32,
          read() {
            throw Error('unexpected read')
          },
        },
      ])
        await rejects(() => p.open(source, { protocol: 'file', ...options }), 'TypeError')
      for (const field of [
        { requests: {} },
        { adaptive: {} },
        { software: true },
        { output: 'unknown' },
      ])
        await rejects(() => p.open(file, { protocol: 'file', ...options, ...field }), 'TypeError')
      await rejects(
        () => p.queue.replace([{ source: location.origin + '/missing', options }]),
        'TypeError',
      )
      check(
        video === stage.querySelector('video') && opened.size === 1,
        'invalid input replaced the session',
      )
      check(!p.stepFrame(1), 'stepping unavailable')
      await rejects(() => p.thumbnail(2), 'Error')
      await rejects(() => p.sound.setDelay(0.1), 'Error')
      await rejects(() => p.sound.setEqualizer('voice'), 'Error')
      p.subtitles.load('1\n00:00:02,000 --> 00:00:04,000\nBrowser output\n')
      p.subtitles.setStyle({ announce: true })
      p.seek(3)
      if (video.seeking) await rejects(() => p.snapshot(), 'Error')
      await until(() => !video.seeking && Math.abs(p.playback.currentTime - 3) < 0.1, 'seek')
      await until(() => p.playback.activeCues.some((c) => c.text === 'Browser output'), 'sidecar')
      check(
        stage.querySelector('[data-xvp-captions]').getAttribute('aria-live') === 'polite',
        'announcement',
      )
      check((await p.snapshot()).size > 1000, 'snapshot')
      check(
        p.buffered.some((r) => r.start <= 3 && r.end > 3),
        'buffered',
      )
      const actualPlay = video.play.bind(video)
      let reject
      // Make an earlier play promise settle after a new command.
      video.play = () =>
        new Promise((_, no) => {
          reject = no
        })
      p.play()
      p.pause()
      video.play = actualPlay
      p.play()
      reject(new DOMException('superseded', 'AbortError'))
      await until(
        () => p.playback.state === 'playing' && p.playback.currentTime > 3.1,
        'new play intent',
      )
      video.pause()
      await until(() => p.playback.state === 'paused', 'native pause')
      await actualPlay()
      await until(() => p.playback.state === 'playing', 'native play')
      p.pause()
      video.play = () => Promise.reject(new DOMException('policy', 'NotAllowedError'))
      p.play()
      await until(() => p.playback.state === 'paused' && p.playback.message, 'play denial')
      video.play = actualPlay
      p.play()
      await until(
        () => p.playback.state === 'playing' && !p.playback.message,
        'resume after denial',
      )
      p.pause()
      p.seek(1)
      video.dispatchEvent(new Event('ended'))
      check(p.playback.state === 'paused', 'stale end')
      class Unreadable extends Blob {
        slice() {
          return {
            arrayBuffer() {
              return Promise.reject(new Error('unreadable'))
            },
          }
        }
      }
      await rejects(
        () => p.open(new Unreadable([file], { type: file.type }), { protocol: 'file', ...options }),
        'XvpError',
      )
      check(p.playback.state === 'error' && !opened.size, 'read failure')
      await rejects(
        () =>
          p.open(new Blob(['#EXTM3U\n#EXTINF:10,\nmissing.mp4\n'], { type: 'video/mp4' }), {
            protocol: 'file',
            ...options,
          }),
        'XvpError',
      )
      check(p.playback.state === 'error' && !opened.size, 'mislabeled playlist')
      const fake = new Uint8Array(32)
      fake.set([0, 0, 0, 24, 102, 116, 121, 112, 105, 115, 111, 109])
      await rejects(
        () => p.open(new Blob([fake], { type: 'video/mp4' }), { protocol: 'file', ...options }),
        'XvpError',
      )
      check(
        p.playback.state === 'error' && !opened.size && p.playback.retries === 0,
        'decoder error',
      )
      const old = open()
      const current = open()
      await rejects(() => old, 'AbortError')
      await current
      check(opened.size === 1, 'replace during open')
      await p.queue.replace([
        { source: file, options },
        { source: file, options },
      ])
      p.seek(p.playback.duration - 0.25)
      p.play()
      await until(() => p.queue.index === 1 && p.playback.state === 'playing', 'queue advance')
      p.pause()
      check(opened.size === 1, 'queue ownership')
      // Starting a player opens and closes one to wake the audio service.
      const held = () => devices.filter((device) => device.state !== 'closed').length
      check(held() === 0, 'unexpected Web Audio device during element playback')
      p.subtitles.load('1\n00:00:02,000 --> 00:00:04,000\nSurvived\n')
      p.setLoop({ start: 2, end: 5 })
      p.seek(3)
      const handoff = p.output.useManaged()
      p.seek(3.25)
      await handoff
      check(held() === 1, 'missing device on managed handoff')
      check(!opened.size && !stage.querySelector('video'), 'released element')
      check(p.queue.index === 1 && p.playback.state === 'paused', 'paused queue selection')
      check(Math.abs(p.playback.currentTime - 3.25) < 0.05, 'handoff seek')
      check(
        p.playback.activeCues.some((c) => c.text === 'Survived'),
        'handoff sidecar',
      )
      check(p.tracks.list.length === 2 && p.subtitles.list.length === 2, 'restored file tracks')
      check(p.stepFrame(1), 'restored stepping')
      await until(() => p.playback.state === 'paused' && p.playback.currentTime > 3.25, 'step')
      p.setLoop(null)
      p.sound.setDelay(0.1)
      p.sound.setEqualizer('voice')
      check((await p.thumbnail(1)).size > 0, 'restored thumbnails')
      await p.tracks.select('audio', p.tracks.list[1].index)
      check(p.tracks.list[1].selected, 'alternate audio')
      await open()
      p.play()
      await until(() => p.playback.currentTime > 0.1, 'running file')
      await p.output.useManaged()
      await until(() => p.playback.state === 'playing' && p.playback.currentTime > 0.3, 'continued')
      p.pause()
      await open()
      p.seek(4)
      const failed = stage.querySelector('video')
      await until(() => !failed.seeking, 'position before failure')
      failed.dispatchEvent(new Event('error'))
      check(!opened.size && p.playback.state === 'error', 'failed element')
      await p.output.useManaged()
      failed.dispatchEvent(new Event('ended'))
      check(
        p.playback.state === 'paused' && Math.abs(p.playback.currentTime - 4) < 0.05,
        'fallback',
      )
      await open()
      const cancelled = p.output.useManaged()
      await Promise.all([rejects(() => cancelled, 'AbortError'), p.open(file)])
      check(
        p.playback.decoder !== 'Browser file' && !stage.querySelector('video') && !opened.size,
        'managed default',
      )
      const managed = p.playback.decoder
      for (let i = 0; i < 5; i++) {
        await open()
        check(opened.size === 1 && stage.querySelectorAll('video').length === 1, 'ownership')
      }
      const destroyed = p.output.useManaged()
      p.destroy()
      await rejects(() => destroyed, 'AbortError')
      check(!stage.childElementCount && !opened.size, 'teardown')
      await p.shutdown()
      check(devices.length > 0 && held() === 0, 'audio device ownership')
      return { managed, remaining: opened.size }
    } finally {
      window.AudioContext = originalAudio
      URL.createObjectURL = originalCreate
      URL.revokeObjectURL = originalRevoke
      p.destroy()
    }
  })
  assert.deepEqual(unexpected, [])
  console.log('Passed browser file, queue, managed handoff and teardown', result)
}
