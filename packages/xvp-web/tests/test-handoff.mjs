import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

// The first path returns a prefix and stops indefinitely. Subsequent
// requests for exactly those bytes see the healthy network path.
export function handoffSuite(media, dir) {
  const transfers = new Map()
  for (const [path, serve] of media.routes) {
    if (!/^\/(low\d+\.ts|low\.m3u8|vod\.mpd|(?:init|chunk)-stream.*\.m4s)$/.test(path)) continue
    for (const mode of ['move', 'cancel', 'auth']) {
      const key = '/' + mode + path
      if (path !== '/low2.ts' && path !== '/chunk-stream0-00003.m4s') {
        media.routes.set(key, serve)
        continue
      }
      media.routes.set(key, (req, res) => {
        const list = transfers.get(key) ?? []
        transfers.set(key, list)
        const entry = { start: performance.now(), socket: req.socket }
        list.push(entry)
        if (list.length > 1) return serve(req, res)
        const data = readFileSync(join(dir, path.slice(1)))
        res.on('close', () => {
          entry.closed = true
        })
        res.writeHead(200, { 'Content-Length': data.length })
        res.write(data.subarray(0, 4096))
      })
    }
  }
  return async function checkHandoff(page) {
    transfers.clear()
    const begin = async (mode, dash = false) => {
      const key = '/' + mode + (dash ? '/chunk-stream0-00003.m4s' : '/low2.ts')
      const url = media.url + '/' + mode + (dash ? '/vod.mpd' : '/low.m3u8')
      await page.evaluate(
        async ([address, auth]) => {
          const p = window.player
          p.volume = 0
          await p.open(address, auth ? { requests: { headers: { 'X-XVP-Test': 'local' } } } : {})
          window.originalVideo = document.querySelector('video')
          window.waits = 0
        },
        [url, mode === 'auth'],
      )
      await page.click('#play')
      await page.waitForFunction(() => window.player.playback.currentTime > 0.35, null, {
        timeout: 4000,
      })
      const end = performance.now() + 2200
      while (!transfers.has(key) && performance.now() < end) await sleep(20)
      assert.ok(transfers.has(key), 'Missing held resource ' + key)
      await page.evaluate(() =>
        window.originalVideo.addEventListener('waiting', () => window.waits++),
      )
      return transfers.get(key)
    }
    for (const dash of [false, true]) {
      const reads = await begin('move', dash)
      const now = performance.now()
      const before = await page.evaluate(() => {
        const p = window.player
        const current = p.playback.currentTime
        const canvas = new OffscreenCanvas(48, 27).getContext('2d', { willReadFrequently: true })
        window.sample = () => {
          canvas.drawImage(window.originalVideo, 0, 0, 48, 27)
          return canvas.getImageData(0, 0, 48, 27).data
        }
        window.beforeMove = window.sample()
        if (!p.notifyNetworkChange() || p.notifyNetworkChange())
          throw Error('Missing or repeated interruption')
        return current
      })
      await page.waitForFunction(() => window.player.playback.currentTime > 4.35, null, {
        timeout: 6000,
      })
      await page.evaluate((at) => {
        const p = window.player
        const s = p.playback
        if (
          s.state !== 'playing' ||
          s.currentTime <= at ||
          s.retries ||
          window.waits ||
          window.originalVideo !== document.querySelector('video')
        )
          throw Error(
            'Lost playback on handoff ' + [s.state, s.currentTime, s.retries, window.waits],
          )
        if (
          window.sample().reduce((sum, v, i) => sum + Math.abs(v - window.beforeMove[i]), 0) < 500
        )
          throw Error('Missing replacement picture')
        p.pause()
      }, before)
      assert.equal(reads.length, 2)
      assert.ok(
        reads[0].closed && reads[0].socket !== reads[1].socket,
        'Prior connection still active',
      )
      const delay = reads[1].start - now
      assert.ok(delay >= 140 && delay < 1500, 'Restart delay ' + delay)
      console.log('Passed network handoff', dash ? 'DASH' : 'HLS', Math.round(delay), 'ms')
    }
    const cancelled = await begin('cancel')
    await page.evaluate(async (url) => {
      const p = window.player
      if (!p.notifyNetworkChange()) throw Error('Nothing to cancel')
      await p.open(url, { protocol: 'file' })
      if (p.notifyNetworkChange()) throw Error('Stale connection')
    }, media.url + '/movie.mp4')
    const protectedReads = await begin('auth')
    await page.evaluate(async () => {
      const p = window.player
      if (p.notifyNetworkChange()) throw Error('Interrupted custom headers')
      await p.shutdown()
    })
    assert.equal(cancelled.length, 1)
    assert.equal(protectedReads.length, 1)
    console.log('Passed handoff cancellation, retirement and custom-header exclusion')
  }
}
