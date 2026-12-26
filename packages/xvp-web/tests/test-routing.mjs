import assert from 'node:assert/strict'

// Both servers and the consumer use the same host and different ports.
// Cookies could reach either server. Only one should receive them.
export function routingSuite(media, proxy, playlist) {
  let leaked = false
  let accepted = 0
  let issued = 0
  let proxied = 0
  let segments = 0
  let appOrigin
  function cors(req, res) {
    assert.equal(req.headers.origin, appOrigin)
    res.setHeader('Access-Control-Allow-Origin', appOrigin)
    res.setHeader('Access-Control-Allow-Credentials', 'true')
    res.setHeader('Access-Control-Expose-Headers', 'Content-Range')
  }
  media.routes.set('/session.mp4', (req, res, serve) => {
    cors(req, res)
    if (req.headers.range === 'bytes=0-8388607' && !req.headers.cookie) {
      res.setHeader('Set-Cookie', 'xvp_demo=ok; Path=/; HttpOnly; SameSite=Lax')
      issued++
      // So little that the rest needs the cookie.
      return serve('bytes=0-1')
    }
    if (req.headers.cookie !== 'xvp_demo=ok') return res.writeHead(401).end()
    accepted++
    serve()
  })
  media.routes.set('/private.m3u8', (req, res) => {
    cors(req, res)
    if (req.headers.cookie !== 'xvp_demo=ok') return res.writeHead(403).end()
    res.end(playlist.replaceAll(/^(low\d+\.ts)$/gm, proxy.url + '/public/$1'))
  })
  for (const name of playlist.match(/^low\d+\.ts$/gm)) {
    proxy.routes.set('/public/' + name, (req, res) => {
      if (req.headers.cookie) leaked = true
      segments++
      media.routes.get('/' + name)(req, res)
    })
  }
  media.routes.set('/forward.mp4', (req, res) => {
    cors(req, res)
    res.writeHead(302, { Location: proxy.url + '/never.mp4' }).end()
  })
  for (const path of ['/mirrored.mp4', '/mirrored.m3u8', '/never.mp4'])
    media.routes.set(path, (_, res) => {
      leaked = true
      res.writeHead(403).end()
    })
  proxy.routes.set('/never.mp4', (_, res) => {
    leaked = true
    res.writeHead(403).end()
  })
  proxy.routes.set('/mirrored.mp4', (req, res, serve) => {
    if (req.headers.cookie || req.url !== '/mirrored.mp4?sample=1') leaked = true
    proxied++
    res.setHeader('Access-Control-Expose-Headers', 'Content-Range')
    serve()
  })
  proxy.routes.set('/mirrored.m3u8', (req, res) => {
    if (req.headers.cookie) leaked = true
    res.end(playlist.replaceAll(/^(low\d+\.ts)$/gm, 'public/$1'))
  })
  return async function checkRouting(page) {
    appOrigin = new URL(page.url()).origin
    const start = { issued, accepted, proxied, segments }
    const play = async () => {
      await page.click('#play')
      await page.waitForFunction(() => window.player.playback.currentTime > 0.3, null, {
        timeout: 6000,
      })
      await page.evaluate(() => window.player.pause())
    }
    await page.evaluate(async (base) => {
      await window.player.open(base + '/session.mp4', {
        protocol: 'file',
        requests: { credentials: 'include' },
      })
    }, media.url)
    await play()
    assert.equal(issued - start.issued, 1)
    assert.ok(accepted - start.accepted >= 2)
    await page.evaluate(
      async ({ base, other }) => {
        const p = window.player
        const rejected = async (path, requests) => {
          const error = await p.probe(base + path, undefined, requests).then(
            () => false,
            () => true,
          )
          if (!error) throw Error('Request unexpectedly succeeded')
        }
        for (const requests of [
          { credentials: 'unknown' },
          { proxyOrigin: other, credentials: 'include' },
          { proxyOrigin: other, headers: { 'X-XVP-Test': 'local' } },
          { proxyOrigin: other, authorize: () => {} },
          { proxyOrigin: 'http://example.org' },
          { proxyOrigin: other + '/path' },
        ]) {
          const invalid = await p.open(base + '/never.mp4', { protocol: 'file', requests }).then(
            () => false,
            (e) => e.name === 'TypeError',
          )
          if (!invalid || p.playback.state !== 'paused')
            throw Error('Invalid settings replaced playback')
        }
        await rejected('/forward.mp4', { credentials: 'include' })
        await p.open(base + '/private.m3u8', {
          protocol: 'hls',
          requests: { credentials: 'include', allowedOrigins: [other] },
        })
      },
      { base: media.url, other: proxy.url },
    )
    await play()
    assert.ok(segments > start.segments)
    const previous = segments
    await page.evaluate(
      async ({ base, proxyOrigin }) => {
        const p = window.player
        const options = { requests: { proxyOrigin } }
        await p.open(base + '/mirrored.mp4?sample=1', { protocol: 'file', ...options })
        p.seek(3)
      },
      { base: media.url, proxyOrigin: proxy.url },
    )
    await page.waitForFunction(
      () =>
        window.player.playback.state === 'paused' &&
        Math.abs(window.player.playback.currentTime - 3) < 0.1,
      null,
      { timeout: 6000 },
    )
    // The start of the file, and what the seek needs.
    assert.ok(proxied - start.proxied >= 2)
    await page.evaluate(
      async ({ base, proxyOrigin }) => {
        await window.player.open(base + '/mirrored.m3u8', {
          protocol: 'hls',
          requests: { proxyOrigin },
        })
      },
      { base: media.url, proxyOrigin: proxy.url },
    )
    await play()
    assert.ok(segments > previous)
    assert.equal(leaked, false)
    console.log('Passed browser cookie storage, scope, redirects, proxy ranges and HLS')
  }
}
