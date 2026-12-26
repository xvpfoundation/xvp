import assert from 'node:assert/strict'
import { readStamp } from './picture-stamp.mjs'

// Whether the worker and its module arrive in the bundle of an application, and work there.
// The browser tests of the SDK check everything else about downloads.
export function downloadSuite(media, movie) {
  let online = false
  let attempts = 0
  media.routes.set('/download.mp4', (req, res) => {
    attempts++
    if (!online) return res.writeHead(503).end()
    if (req.headers['x-xvp-test'] !== 'local') return res.writeHead(401).end()
    const [, first, last] = /^bytes=(\d+)-(\d*)$/.exec(req.headers.range)
    const end = Math.min(Number(last || Infinity), movie.length - 1)
    res.setHeader('Access-Control-Expose-Headers', 'Content-Range')
    res.setHeader('Content-Range', `bytes ${first}-${end}/${movie.length}`)
    res.writeHead(206).end(movie.subarray(Number(first), end + 1))
  })
  return async function checkDownloads(page) {
    online = true
    const bytes = await page.evaluate(async (source) => {
      const requests = {
        authorize: ({ status }) =>
          status === 401 ? { headers: { 'X-XVP-Test': 'local' } } : undefined,
      }
      window.downloads = await window.openDownloads({ name: 'test', requests })
      const download = window.downloads.add(source, { id: 'film' })
      await download.finished()
      return download.bytes
    }, media.url + '/download.mp4')
    assert.equal(bytes, movie.length)
    online = false
    const before = attempts
    await page.evaluate(async () => {
      window.downloads.close()
      window.downloads = await window.openDownloads({ name: 'test' })
      await window.player.open(window.downloads.get('film'), { startTime: 3.25 })
    })
    await page.waitForFunction(
      () =>
        window.player.playback.state === 'paused' &&
        Math.abs(window.player.playback.currentTime - 3.25) < 0.1,
      null,
      { timeout: 6000 },
    )
    assert.equal(await page.evaluate(readStamp), 3.25)
    await page.click('#play')
    await page.waitForFunction(() => window.player.playback.currentTime > 3.6, null, {
      timeout: 6000,
    })
    assert.equal(attempts, before)
    const left = await page.evaluate(async () => {
      await window.downloads.get('film').remove()
      return window.downloads.list.length
    })
    assert.equal(left, 0)
    console.log('Passed a download that plays without its server')
  }
}
