import assert from 'node:assert/strict'

// Sample the same decoded picture on each side of a local rewind. Keep
// manifest refreshes enabled and count only actual segment transfers.
export function historySuite(media) {
  let index = 0
  return async function checkHistory(page) {
    const event = media.url + '/event.m3u8?run=history-' + ++index
    const reads = () => media.requests.filter((r) => /^\/vod\d+\.ts$/.test(r.path)).length
    await page.evaluate(async (url) => {
      const p = window.player
      p.volume = 0
      for (const historySeconds of [4, 5.5, 121, NaN, Infinity]) {
        const failed = await p.open(url, { protocol: 'hls', adaptive: { historySeconds } }).then(
          () => false,
          (e) => e.name === 'RangeError',
        )
        if (!failed) throw Error('Accepted invalid retention')
      }
      await p.open(url, { protocol: 'hls', adaptive: { historySeconds: 5 } })
      for (const value of [0, -1, Infinity, NaN]) {
        try {
          p.instantReplay(value)
        } catch (e) {
          if (e.name === 'RangeError') continue
        }
        throw Error('Accepted invalid replay duration')
      }
      p.seek(1.25)
    }, event)
    await page.waitForFunction(
      () => {
        const p = window.player
        const video = document.querySelector('video')
        return (
          !video.seeking &&
          video.readyState >= 2 &&
          p.buffered.some((r) => r.start <= 1.25 && r.end > 7)
        )
      },
      null,
      { timeout: 6000 },
    )
    const picture = () =>
      page.evaluate(() => {
        const image = document.createElement('canvas')
        image.getContext('2d').drawImage(document.querySelector('video'), 0, 0, 64, 36)
        return image.toDataURL()
      })
    const before = await picture()
    await page.evaluate(() => window.player.seek(6.25))
    const settled = (time) =>
      page.waitForFunction(
        (t) => {
          const v = document.querySelector('video')
          return !v.seeking && v.readyState >= 2 && Math.abs(v.currentTime - t) < 0.02
        },
        time,
        { timeout: 4000 },
      )
    await settled(6.25)
    const later = await picture()
    assert.ok(later !== before)
    const count = reads()
    const result = await page.evaluate(() => {
      const p = window.player
      const { start, end } = p.playback.localHistory
      return [end - start, p.instantReplay(5.1), p.instantReplay(5), p.playback.state]
    })
    assert.deepEqual(result, [5, false, true, 'paused'])
    await settled(1.25)
    assert.ok((await picture()) === before, 'Replay returned a different picture')
    assert.equal(reads(), count)
    await page.click('#play')
    await page.waitForFunction(() => window.player.playback.currentTime > 2.25, null, {
      timeout: 4000,
    })
    await page.evaluate(() => {
      const p = window.player
      if (!p.instantReplay(0.75)) throw Error('No playing replay')
      if (p.playback.currentTime > 2 || p.playback.state === 'paused')
        throw Error('Lost playing intent')
    })
    await page.waitForFunction(() => window.player.playback.currentTime > 2.35, null, {
      timeout: 4000,
    })
    assert.equal(reads(), count)
    await page.evaluate(async (url) => {
      const p = window.player
      if (!p.goLive()) throw Error('Could not return to live')
      await p.open(url + '/vod.mpd', { protocol: 'dash' })
      if (p.playback.localHistory || p.instantReplay(1)) throw Error('History survived replacement')
    }, media.url)
    console.log(
      'Passed local live history, picture replay, read count, playing replay and replacement',
    )
  }
}

// Let the server expire the entire starting window. Playback must rewind
// farther than the normal eviction threshold without reloading old segments.
export function expiredHistorySuite(media) {
  return async function checkExpiredHistory(page) {
    await page.evaluate(async (url) => {
      const p = window.player
      p.volume = 0
      await p.open(url + '/live.m3u8', { protocol: 'hls', adaptive: { historySeconds: 45 } })
    }, media.url)
    const start = await page.evaluate(() => window.player.playback.currentTime)
    await page.click('#play')
    await page.waitForFunction((t) => window.player.playback.currentTime >= t, start + 41, {
      timeout: 51000,
    })
    const before = media.requests.length
    const result = await page.evaluate(() => {
      const p = window.player
      p.pause()
      const { state, currentTime, localHistory, retries } = p.playback
      const ok = p.instantReplay(36)
      return { state, currentTime, localHistory, retries, ok }
    })
    console.log('Expired live replay', result)
    assert.equal(result.state, 'paused')
    assert.equal(result.retries, 0)
    assert.equal(result.ok, true)
    await page.waitForFunction(
      (t) => {
        const v = document.querySelector('video')
        return !v.seeking && v.paused && v.readyState >= 2 && Math.abs(v.currentTime - t) < 0.02
      },
      result.currentTime - 36,
      { timeout: 4000 },
    )
    await page.click('#play')
    await page.waitForFunction(
      (t) => window.player.playback.currentTime > t,
      result.currentTime - 35,
      { timeout: 4000 },
    )
    const recent = media.requests.slice(before)
    assert.equal(recent.filter((r) => r.path.endsWith('.ts')).length, 0)
    assert.equal(await page.evaluate(() => window.player.playback.retries), 0)
    await page.evaluate(() => window.player.pause())
  }
}
