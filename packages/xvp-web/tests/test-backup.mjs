import assert from 'node:assert/strict'

// Use actual response codes, element replacement, and an HLS playlist
// that remains available over HTTP but stops advancing at its live edge.
export function backupSuite(media, cdn, playlist) {
  const served = []
  for (const [name, status] of [
    ['out', 503],
    ['down', 502],
    ['denied', 403],
    ['hold', 503],
    ['busy', 429],
  ]) {
    media.routes.set('/backup-' + name, (_, res) => {
      if (name === 'hold') {
        res.setHeader('Access-Control-Expose-Headers', 'Retry-After')
        res.setHeader('Retry-After', '5')
      }
      res.writeHead(status).end()
    })
  }
  media.routes.set('/frozen.m3u8', (_, res) =>
    res.end(playlist.replace('#EXT-X-PLAYLIST-TYPE:VOD', '').replace('#EXT-X-ENDLIST', '')),
  )
  cdn.routes.set('/backup.m3u8', (req, res) => {
    served.push({ cookie: req.headers.cookie, auth: req.headers.authorization })
    res.end(playlist)
  })
  return async function checkBackups(page) {
    served.length = 0
    const origins = [media.url, cdn.url + '/backup.m3u8']
    await page.evaluate(async ([base, backup]) => {
      const p = window.player
      p.volume = 0
      const open = (name, alternateURLs = [backup], extra = {}) =>
        p.open(base + '/backup-' + name, { protocol: 'hls', alternateURLs, ...extra })
      const rejected = async (promise) => {
        try {
          await promise
        } catch {
          return
        }
        throw Error('Expected failure')
      }
      for (const list of [
        [],
        [backup, backup],
        [base + '/backup-out'],
        [backup + '?token=SECRET'],
        ['http://elsewhere.invalid'],
        [backup, backup, backup],
      ])
        await rejected(open('out', list))
      await rejected(open('out', [backup], { requests: { credentials: 'include' } }))
      for (const name of ['denied', 'hold', 'busy']) {
        await rejected(open(name))
        if (p.playback.endpointIndex || p.playback.retries) throw Error('Unexpected switch')
      }
      const pending = open('out').then(
        () => 'success',
        (e) => e.name,
      )
      const start = performance.now()
      while (p.playback.state !== 'reconnecting') {
        if (performance.now() - start > 2000)
          throw Error('Missing backup timer: ' + p.playback.state)
        await new Promise((resolve) => setTimeout(resolve, 10))
      }
      if (p.playback.retries || p.playback.endpointIndex) throw Error('Premature charge')
      await p.open(base + '/low.m3u8')
      if ((await pending) !== 'AbortError') throw Error('No cancellation')
      const before = performance.now()
      await open('out', [base + '/backup-down', backup])
      if (performance.now() - before < 2950) throw Error('Skipped backoff')
      const { state, endpointIndex, retries } = p.playback
      if (state !== 'paused' || endpointIndex !== 2 || retries !== 2)
        throw Error('Backup opens lost intent')
      if (JSON.stringify(p.qualityReport()).includes(backup)) throw Error('Exposed backup URL')
    }, origins)
    assert.deepEqual(served, [{ cookie: undefined, auth: undefined }])
    await page.click('#play')
    await page.waitForFunction(() => window.player.playback.currentTime > 0.4, null, {
      timeout: 4000,
    })
    await page.evaluate(async (base) => {
      const p = window.player
      await p.open(base + '/backup-out', { protocol: 'dash', alternateURLs: [base + '/vod.mpd'] })
      if (
        p.playback.retries !== 1 ||
        p.playback.endpointIndex !== 1 ||
        p.playback.state !== 'paused'
      )
        throw Error('DASH backup')
      await p.open(base + '/frozen.m3u8', { protocol: 'hls', alternateURLs: [base + '/live.m3u8'] })
      window.primaryVideo = document.querySelector('video')
      window.primarySource = window.primaryVideo.src
    }, media.url)
    await page.click('#play')
    await page.waitForFunction(
      () =>
        window.player.playback.endpointIndex === 1 && window.player.playback.state === 'playing',
      null,
      { timeout: 16000 },
    )
    const after = await page.evaluate(() => {
      const p = window.player
      const { currentTime, retries, live } = p.playback
      // Safari keeps the element, which holds the permission to play sound.
      const { isConnected, src } = window.primaryVideo
      const kept = isConnected && src === window.primarySource
      if (!live || retries !== 1 || kept)
        throw Error('Failed live recovery ' + JSON.stringify({ live, retries, kept }))
      const canvas = document.createElement('canvas')
      const context = canvas.getContext('2d', { willReadFrequently: true })
      window.readBackupFrame = () => {
        context.drawImage(document.querySelector('video'), 0, 0, 48, 27)
        return context.getImageData(0, 0, 48, 27).data
      }
      window.firstBackupFrame = window.readBackupFrame()
      return currentTime
    })
    await page.waitForFunction(
      (time) => {
        if (window.player.playback.currentTime <= time + 0.5) return false
        return (
          window
            .readBackupFrame()
            .reduce((sum, value, i) => sum + Math.abs(value - window.firstBackupFrame[i]), 0) > 500
        )
      },
      after,
      {
        timeout: 4000,
      },
    )
    await page.evaluate(() => window.player.pause())
    console.log(
      'Passed HLS and DASH backup selection, refusal, cancellation and stalled live recovery',
    )
  }
}
