import assert from 'node:assert/strict'

// Real native file playback, without opening device pickers, watching
// the local network or sending media to any external receiver.
export function castSuite(media, movie) {
  media.routes.set('/public.mp4', (req, res) => {
    const range = /^bytes=(\d+)-(\d*)$/.exec(req.headers.range ?? '')
    const start = range ? Number(range[1]) : 0
    const end = Math.min(movie.length - 1, Number(range?.[2] || movie.length - 1))
    if (start > end) return res.writeHead(416).end()
    if (range) res.setHeader('Content-Range', 'bytes ' + start + '-' + end + '/' + movie.length)
    res.writeHead(range ? 206 : 200, {
      'Content-Type': 'video/mp4',
      'Accept-Ranges': 'bytes',
      'Content-Length': end - start + 1,
    })
    res.end(movie.subarray(start, end + 1))
  })
  return async (page) => {
    const publicFile = media.url + '/public.mp4'
    const state = await page.evaluate(async (url) => {
      const p = window.player
      p.volume = 0
      await p.open(url, { output: 'browser' })
      const video = document.querySelector('video')
      if (
        video?.currentSrc !== url ||
        p.playback.castAvailable !== undefined ||
        p.playback.live ||
        p.playback.retries
      )
        throw Error('Incorrect delegated source')
      const expected = video.remote?.prompt
        ? video.remote.state
        : video.webkitShowPlaybackTargetPicker
          ? 'disconnected'
          : 'unsupported'
      if (p.playback.castState !== expected) throw Error('Unexpected receiver state')
      for (const invalid of [
        url + '?token=hidden',
        'http://example.test/clip.mp4',
        'https://user@example.test/clip.mp4',
        'https://example.test/live.m3u8',
        'blob:' + url,
      ]) {
        let refused = false
        try {
          await p.open(invalid, { output: 'browser' })
        } catch {
          refused = true
        }
        if (!refused || !video.isConnected || video.currentSrc !== url)
          throw Error('Unsafe address replaced the player')
      }
      await p.open(url + '#private', { output: 'browser' })
      window.publicElement = document.querySelector('video')
      if (window.publicElement.currentSrc !== url) throw Error('Showed a fragment to a receiver')
      return expected
    }, publicFile)
    await page.click('#play')
    await page.waitForFunction(
      () => window.player.playback.currentTime > 0.3 && window.player.playback.presented > 0,
      null,
      { timeout: 5000 },
    )
    await page.evaluate(() => {
      window.player.pause()
      window.player.seek(3.38)
    })
    await page.waitForFunction(
      () => !window.publicElement.seeking && window.player.playback.state === 'paused',
      null,
      { timeout: 4000 },
    )
    const stamp = await page.evaluate(async (url) => {
      const p = window.player
      const old = window.publicElement
      const ctx = new OffscreenCanvas(100, 50).getContext('2d')
      ctx.drawImage(old, 0, 0, 100, 50)
      const pixels = ctx.getImageData(0, 0, 100, 50).data
      let bits = 0
      for (let i = 0; i < 5; i++) if (pixels[4 * (202 + 5 * i)] > 128) bits |= 1 << i
      await p.open(url, { protocol: 'file' })
      if (old.isConnected || old.hasAttribute('src') || p.playback.castState !== undefined)
        throw Error('Stale cast element')
      for (const action of [() => p.output.promptCast(), () => p.output.setCastDiscovery(true)]) {
        let message
        try {
          await action()
        } catch (e) {
          message = e.message
        }
        if (message !== 'Open a public cast file first.')
          throw Error('Receiver controls leaked to local media')
      }
      return bits / 4
    }, media.url + '/stamped-raw.mp4')
    assert.equal(stamp, 3.25)
    console.log('Passed public browser file, seek stamp, policy and cleanup. Receiver state', state)
  }
}
