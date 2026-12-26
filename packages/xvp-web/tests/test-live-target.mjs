import assert from 'node:assert/strict'

// Hold the last playlist until the player has followed live, then end it
// without replacing the element. Keep the requested rate independent.
export function liveTargetSuite(media) {
  let index = 0
  return async function checkLiveTarget(page) {
    // A media interruption and a failed seek can both stop the playhead.
    // Keep only local time, state and buffer bounds on failure.
    const onTimeout = async (error) => {
      const status = await page
        .evaluate(() => {
          const { state, currentTime, retries, liveOffset, catchingUp } = window.player.playback
          const video = window.eventPlayer
          return {
            state,
            currentTime,
            retries,
            liveOffset,
            catchingUp,
            buffered: window.player.buffered,
            paused: video.paused,
            seeking: video.seeking,
            ready: video.readyState,
            visible: !document.hidden,
            wallMs: Date.now(),
          }
        })
        .catch(() => undefined)
      console.error('Event playback failed', status)
      throw error
    }
    const event = media.url + '/event.m3u8?run=rate-' + ++index
    await page.evaluate(async (url) => {
      const p = window.player
      for (const liveTargetSeconds of [0, 1.49, 61, Infinity, NaN]) {
        const bad = await p.open(url, { protocol: 'hls', adaptive: { liveTargetSeconds } }).then(
          () => false,
          (e) => e.name === 'RangeError',
        )
        if (!bad) throw Error('Invalid live target accepted')
      }
      await p.open(url, { protocol: 'hls', adaptive: { liveTargetSeconds: 1.5 } })
      window.eventPlayer = document.querySelector('video')
    }, event)
    await page.waitForFunction(() => window.player.playback.liveOffset >= 4, null, {
      timeout: 6000,
    })
    await page.click('#play')
    await page
      .waitForFunction(
        () =>
          window.player.playback.catchingUp &&
          Math.abs(window.eventPlayer.playbackRate - 1.05) < 0.001,
        null,
        { timeout: 7000 },
      )
      .catch(onTimeout)
    const start = await page.evaluate(() => window.player.playback.currentTime)
    await page.waitForFunction((time) => window.player.playback.currentTime > time + 0.25, start, {
      timeout: 4000,
    })
    await page.evaluate(() => {
      const p = window.player
      const video = window.eventPlayer
      p.playbackRate = 0.75
      if (video.playbackRate !== 0.75 || p.playback.catchingUp)
        throw Error('Manual rate overridden')
      p.playbackRate = 1
      p.seek(p.playback.liveWindow.start)
    })
    await page
      .waitForFunction(
        () =>
          !window.eventPlayer.seeking &&
          window.player.playback.state === 'playing' &&
          window.player.playback.currentTime > 1.5,
        null,
        { timeout: 7000 },
      )
      .catch(onTimeout)
    await page.evaluate(() => {
      const p = window.player
      if (p.playback.catchingUp || window.eventPlayer.playbackRate !== 1)
        throw Error('Rewind accelerated')
      p.pause()
      if (
        !p.goLive() ||
        Math.abs(p.playback.liveOffset - 1.5) > 0.1 ||
        p.playback.state !== 'paused'
      )
        throw Error('Incorrect live target')
    })
    const response = await page.request.get(event + '&finish=1')
    assert.equal(response.status(), 204)
    await page.click('#play')
    await page.waitForFunction(
      () => !window.player.playback.live && window.player.playback.duration >= 11,
      null,
      { timeout: 10000 },
    )
    const final = await page.evaluate(() => {
      const p = window.player
      p.pause()
      return [
        window.eventPlayer === document.querySelector('video'),
        window.eventPlayer.playbackRate,
        p.playback.liveOffset,
        p.playback.catchingUp,
        p.playback.retries,
      ]
    })
    assert.deepEqual(final, [true, 1, undefined, undefined, 0])
    console.log('Passed live catch-up, manual rate, rewind, go-live target and event finalization')
  }
}
