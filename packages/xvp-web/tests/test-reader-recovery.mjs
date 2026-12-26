import assert from 'node:assert/strict'
import { setTimeout as sleep } from 'node:timers/promises'
import { readStamp } from './picture-stamp.mjs'

// Force loss after the initial preview, while paused. HTTP 429 bypasses
// transient range retries and exercises the file-level recovery timer.
export function recoverySuite(media, movie) {
  let unavailable = false
  const attempts = []
  media.routes.set('/recover-reader.mp4', (req, res) => {
    const range = req.headers.range?.match(/^bytes=(\d+)-(\d*)$/)
    if (!range) return res.writeHead(416).end()
    attempts.push({ at: performance.now(), unavailable })
    if (unavailable) return res.writeHead(429).end()
    const first = Number(range[1])
    const last = Math.min(Number(range[2] || Infinity), movie.length - 1)
    res
      .writeHead(206, {
        'Content-Type': 'video/mp4',
        'Content-Range': 'bytes ' + first + '-' + last + '/' + movie.length,
        'Content-Length': last - first + 1,
        'Access-Control-Expose-Headers': 'Content-Range',
      })
      .end(movie.subarray(first, last + 1))
  })
  // Both readers wait on the refused range. Give the page time to hear of it.
  const refused = async () => {
    const count = attempts.length
    const limit = performance.now() + 5000
    while (!attempts.slice(count).some((a) => a.unavailable)) {
      assert.ok(performance.now() < limit, 'The seek needed no request')
      await sleep(20)
    }
    await sleep(150)
  }
  return async function checkRecovery(page) {
    const address = media.url + '/recover-reader.mp4'
    await page.evaluate(async (url) => {
      await window.player.open(url)
    }, address)
    const decoder = await page.evaluate(() => window.player.playback.decoder)
    const start = attempts.length
    unavailable = true
    const lost = refused()
    await page.evaluate(() => window.player.seek(37.75))
    await lost
    unavailable = false
    const pending = await page.evaluate(() => {
      const p = window.player
      p.seek(38)
      p.seek(40.5)
      p.seek(39.25)
      return p.playback.retries
    })
    assert.equal(pending, 0)
    await page.waitForFunction(
      () =>
        window.player.playback.state === 'paused' &&
        Math.abs(window.player.playback.currentTime - 39.25) < 0.01,
      null,
      { timeout: 5500 },
    )
    const loss = attempts[start]
    const replacement = attempts.slice(start).find((a) => !a.unavailable)
    assert.ok(loss.unavailable && replacement)
    assert.ok(replacement.at - loss.at >= 950, 'Seek bypassed reader backoff')
    assert.equal(await page.evaluate(readStamp), 3.25)
    const result = await page.evaluate(() => {
      const { retries, decoder: output } = window.player.playback
      return { retries, output }
    })
    assert.deepEqual(result, { retries: 1, output: decoder })
    await page.click('#play')
    await page.waitForFunction(() => window.player.playback.currentTime > 39.5, null, {
      timeout: 5000,
    })
    unavailable = true
    const again = refused()
    await page.evaluate(() => {
      window.player.pause()
      window.player.seek(24)
    })
    await again
    await page.evaluate(() => window.player.destroy())
    const before = attempts.length
    await sleep(2200)
    assert.equal(attempts.length, before)
    unavailable = false
    console.log('Passed paused reader loss, seek coalescing, one charged retry and teardown')
  }
}
