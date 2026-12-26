import assert from 'node:assert/strict'

// Fixed, public test values only. Keep query strings and request headers out of reports.
export function authorizationSuite(media, cdn, playlist) {
  let challenged = 0
  let renewed = 0
  let refused = 0
  let leaked = false
  media.routes.set('/renew.mp4', (req, res, file) => {
    res.setHeader('Access-Control-Expose-Headers', 'Content-Range')
    if (req.headers['x-xvp-test'] !== 'local' || req.url !== '/renew.mp4?ticket=current') {
      challenged++
      return res.writeHead(401).end()
    }
    renewed++
    // A server may give less than it was asked for. What is missing then needs another ticket.
    const { range } = req.headers
    return file(range === 'bytes=0-8388607' ? 'bytes=0-1' : range)
  })
  media.routes.set('/refused.mp4', (_, res) => {
    refused++
    res.writeHead(403).end()
  })
  media.routes.set('/renew.m3u8', (req, res) => {
    if (req.url !== '/renew.m3u8?ticket=current') return res.writeHead(403).end()
    res.end(playlist.replaceAll(/^(low\d+\.ts)$/gm, cdn.url + '/$1'))
  })
  cdn.routes.set('/refused.mp4', (_, res) => {
    leaked = true
    res.writeHead(403).end()
  })

  return async function checkAuthorization(page) {
    const before = { challenged, renewed, refused, cdn: cdn.requests.length }
    const initialChallenges = await page.evaluate(async (base) => {
      const p = window.player
      let challenges = 0
      const requests = {
        allowedOrigins: [],
        async authorize({ url, status, signal }) {
          signal.throwIfAborted()
          if (!status) return
          if (status !== 401) throw Error('Wrong challenge')
          challenges++
          return { url: url.split('?')[0] + '?ticket=current', headers: { 'X-XVP-Test': 'local' } }
        },
      }
      const resource = base + '/renew.mp4?ticket=expired'
      const info = await p.probe(resource, undefined, requests)
      if (!info.width) throw Error('Missing authenticated probe picture')
      await p.open(resource, { protocol: 'file', requests })
      if (!(await p.snapshot()).size) throw Error('Missing authenticated first picture')
      p.seek(3)
      return challenges
    }, media.url)
    await page.waitForFunction(
      () =>
        window.player.playback.state === 'paused' &&
        Math.abs(window.player.playback.currentTime - 3) < 0.1,
      null,
      { timeout: 6000 },
    )
    await page.click('#play')
    await page.waitForFunction(() => window.player.playback.currentTime > 3.25, null, {
      timeout: 6000,
    })
    assert.ok(initialChallenges >= 4 && renewed - before.renewed > initialChallenges)
    assert.ok(challenged - before.challenged >= renewed - before.renewed)
    await page.evaluate(
      async ({ base, other }) => {
        const p = window.player
        p.pause()
        const probe = (authorize, timeoutMs = 3000) =>
          p.probe(base + '/refused.mp4', undefined, { authorize, timeoutMs })
        async function expectRejection(action) {
          try {
            await action()
          } catch (error) {
            if (error.message.includes('PRIVATE')) throw Error('Provider detail surfaced')
            return error.name
          }
          throw Error('Unexpected successful authorization')
        }
        for (const authorize of [
          () => ({ url: other + '/refused.mp4' }),
          () => ({ url: base + '/movie.mp4' }),
          () => ({ headers: { range: 'bytes=0-5' } }),
          () => ({ headers: { 'If-Range': 'unsafe' } }),
          () => {
            throw Error('PRIVATE')
          },
        ])
          await expectRejection(() => probe(authorize))
        let calls = 0
        await expectRejection(() =>
          probe(({ status }) => {
            calls++
            if (status !== undefined && status !== 403) throw Error('Wrong rejection status')
            return { headers: { 'X-XVP-Test': 'local' } }
          }),
        )
        if (calls !== 2) throw Error('Repeated authorization challenge')
        let observed, notify
        const event = new Promise((resolve) => {
          notify = resolve
        })
        const timeout = await expectRejection(() =>
          probe(
            ({ signal }) =>
              new Promise(() => {
                observed = signal
                signal.addEventListener('abort', notify, { once: true })
              }),
            100,
          ),
        )
        if (!observed?.aborted || timeout !== 'TimeoutError')
          throw Error('Missing provider deadline')
        // A promise microtask can run between abort listeners in a browser.
        // Require the provider's listener as well as the SDK's rejection.
        await Promise.race([
          event,
          new Promise((_, fail) =>
            setTimeout(() => fail(Error('Provider never observed cancellation')), 1000),
          ),
        ])

        // Allow length negotiation, then leave the probe worker waiting on the host.
        let waiting,
          release,
          cancelled = false,
          callsToHost = 0
        const pending = new Promise((resolve) => {
          waiting = resolve
        })
        const opening = p
          .open(base + '/renew.mp4?ticket=current', {
            protocol: 'file',
            requests: {
              headers: { 'X-XVP-Test': 'local' },
              authorize({ signal }) {
                if (++callsToHost === 1) return
                return new Promise((resolve) => {
                  release = resolve
                  signal.onabort = () => {
                    cancelled = true
                  }
                  waiting()
                })
              },
            },
          })
          .then(
            () => false,
            (e) => e.name === 'AbortError',
          )
        await Promise.race([
          pending,
          new Promise((_, reject) =>
            setTimeout(() => reject(Error('Missing worker request')), 5000),
          ),
        ])
        await p.open(base + '/movie.mp4')
        release({ url: other + '/refused.mp4' })
        if (!cancelled || !(await opening)) throw Error('Stale authorization survived replacement')
        await p.open(base + '/renew.m3u8', {
          protocol: 'hls',
          requests: {
            allowedOrigins: [other],
            authorize({ url, status }) {
              if (new URL(url).origin !== base) throw Error('Cross-origin callback')
              if (status === 403)
                return {
                  url: base + '/renew.m3u8?ticket=current',
                  headers: { 'X-XVP-Test': 'local' },
                }
            },
          },
        })
      },
      { base: media.url, other: cdn.url },
    )
    await page.click('#play')
    await page.waitForFunction(() => window.player.playback.currentTime > 0.25, null, {
      timeout: 6000,
    })
    await page.evaluate(() => window.player.pause())
    assert.equal(refused - before.refused, 2)
    assert.equal(leaked, false)
    const segments = cdn.requests.slice(before.cdn)
    assert.ok(segments.length && segments.every((entry) => !entry.tagged))
    console.log(
      'Passed renewed file ranges and HLS, denial bounds, header isolation, timeout and worker cancellation',
    )
  }
}
