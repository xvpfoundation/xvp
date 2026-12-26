import assert from 'node:assert/strict'

// Both origins serve the same public segments. Break the primary at the
// start and again during playback without replacing the element or decoder.
export function mirrorSuite(media, cdn, playlist, mpd) {
  const served = []
  let leak = false
  media.routes.set('/outage/stream.m3u8', (_, res) => res.end(playlist))
  media.routes.set('/outage/stream.mpd', (_, res) => res.end(mpd))
  for (const [path, serve] of media.routes) {
    if (!/^\/(low\d+\.ts|(?:init|chunk)-stream.*\.m4s)$/.test(path)) continue
    const name = '/outage' + path
    media.routes.set(name, (req, res) => {
      if (path === '/low1.ts' || path.includes('00002.m4s')) return serve(req, res)
      res.writeHead(503).end()
    })
    cdn.routes.set(name, (req, res) => {
      if (req.headers.cookie || req.headers.referer || req.headers.authorization) leak = true
      served.push(name)
      serve(req, res)
    })
  }
  for (const mode of ['denied', 'signed', 'later', 'cancel', 'exhaust']) {
    media.routes.set('/' + mode + '.m3u8', (_, res) =>
      res.end(
        playlist.replace('low0.ts', mode + '.ts' + (mode === 'signed' ? '?token=private' : '')),
      ),
    )
    media.routes.set('/' + mode + '.ts', (_, res) => {
      if (mode === 'later') {
        res.setHeader('Access-Control-Expose-Headers', 'Retry-After')
        res.setHeader('Retry-After', '5')
      }
      res.writeHead(mode === 'denied' ? 403 : 503).end()
    })
    cdn.routes.set('/' + mode + '.ts', (_, res) => {
      served.push(mode)
      res.writeHead(503).end()
    })
  }

  return async function checkMirror(page) {
    served.length = 0
    await page.evaluate(
      async ([base, mirror]) => {
        const p = window.player
        p.volume = 0
        for (const options of [
          { adaptiveMirrorOrigin: base },
          { adaptiveMirrorOrigin: 'http://example.org' },
          { adaptiveMirrorOrigin: mirror + '/path' },
          { allowedOrigins: [] },
          { credentials: 'include' },
          { headers: { Authorization: 'private' } },
          { authorize: () => undefined },
          { proxyOrigin: mirror },
        ]) {
          const denied = await p
            .open(base + '/outage/stream.m3u8', {
              requests: { adaptiveMirrorOrigin: mirror, ...options },
            })
            .then(
              () => false,
              (e) => e.name === 'TypeError',
            )
          if (!denied) throw Error('Invalid mirror accepted')
        }
        window.openMirrored = (path) =>
          p.open(base + '/' + path, { requests: { adaptiveMirrorOrigin: mirror } })
        for (const mode of ['denied', 'signed', 'later', 'exhaust']) {
          const failed = await window.openMirrored(mode + '.m3u8').then(
            () => false,
            () => true,
          )
          if (!failed) throw Error('Expected failure for ' + mode)
        }
      },
      [media.url, cdn.url],
    )
    // Only a server that is down for good is asked for again, at the mirror.
    assert.ok(served.length && served.every((mode) => mode === 'exhaust'), served.join())
    const cancelled = page.waitForResponse(media.url + '/cancel.ts')
    await page.evaluate(() => {
      window.cancelResult = window.openMirrored('cancel.m3u8').catch((e) => e.name)
    })
    await cancelled
    for (const file of ['stream.m3u8', 'stream.mpd']) {
      served.length = 0
      await page.evaluate((name) => window.openMirrored('outage/' + name), file)
      assert.equal(await page.evaluate(() => window.cancelResult), 'AbortError')
      await page.click('#play')
      await page.waitForFunction(() => window.player.playback.currentTime > 4.2, null, {
        timeout: 10000,
      })
      const { mirroredResources, retries, presented } = await page.evaluate(() => {
        window.player.pause()
        return window.player.playback
      })
      assert.ok(presented > 0)
      assert.equal(retries, 0)
      assert.ok(mirroredResources >= 2)
      assert.equal(mirroredResources, served.length)
      assert.ok(served.every((name) => name.startsWith('/outage/')))
      assert.equal(leak, false)
    }
    await page.evaluate(() => window.player.shutdown())
    console.log('Passed HLS and DASH mirror playback, exclusions, cancellation and exhaustion')
  }
}
