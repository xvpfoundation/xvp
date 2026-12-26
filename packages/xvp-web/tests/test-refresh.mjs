// Compare the player's inferred source rate with a 24 fps stamped file
// and its observed callback rate with a separate animation callback.
export async function checkRefresh(page, base) {
  await page.evaluate(async (url) => {
    const p = window.player
    p.volume = 0
    await p.open(url + '/stamped-raw.mp4', { protocol: 'file' })
    for (const modes of [[NaN], [0], [1001], ['60'], Array(65).fill(60)]) {
      let rejected = false
      try {
        p.picture.matchDisplayRate(modes)
      } catch (e) {
        rejected = e instanceof RangeError
      }
      if (!rejected) throw Error('Invalid display mode accepted')
    }
    if (p.playback.contentFps || p.playback.refreshHz || p.picture.matchDisplayRate([120]))
      throw Error('Premature cadence')
    const samples = (window.refreshSamples = [])
    function observe(t) {
      if (samples.length < 2048) {
        samples.push(t)
        window.refreshTask = requestAnimationFrame(observe)
      }
    }
    window.refreshTask = requestAnimationFrame(observe)
  }, base)
  await page.click('#play')
  await page.waitForFunction(() => window.player.playback.currentTime > 2.5, null, {
    timeout: 6500,
  })
  const result = await page.evaluate(async (url) => {
    const p = window.player
    const frames = window.refreshSamples.slice(-33)
    cancelAnimationFrame(window.refreshTask)
    const actual = p.playback
    const gaps = frames
      .slice(1)
      .map((t, i) => t - frames[i])
      .sort((a, b) => a - b)
    const median = gaps[Math.floor(gaps.length / 2)]
    if (
      actual.contentFps !== 24 ||
      actual.state !== 'playing' ||
      frames.length !== 33 ||
      !(Math.abs(1000 / actual.refreshHz - median) < 1.5)
    )
      throw Error('Cadence mismatch ' + JSON.stringify([actual.contentFps, actual.refreshHz, gaps]))
    if (
      p.picture.matchDisplayRate([60, 120, 48, 50]) !== 48 ||
      p.picture.matchDisplayRate([23.976, 60]) !== undefined ||
      p.picture.matchDisplayRate([]) !== undefined
    )
      throw Error('Wrong display suggestion')
    const canvas = document.querySelector('canvas')
    const ctx = new OffscreenCanvas(100, 50).getContext('2d')
    ctx.drawImage(canvas, 0, 0, 100, 50)
    const pixels = ctx.getImageData(0, 0, 100, 50).data
    let bits = 0
    for (let i = 0; i < 5; i++) if (pixels[4 * (202 + 5 * i)] > 128) bits |= 1 << i
    if (Math.abs(bits / 4 - actual.currentTime) > 0.35) throw Error('Stale cadence picture')
    p.pause()
    if (p.playback.refreshHz !== undefined) throw Error('Stale callback estimate')
    p.playbackRate = 1.25
    if (p.picture.matchDisplayRate([48, 60, 120]) !== 60) throw Error('Ignored playback rate')
    p.seek(3.375)
    if (p.picture.matchDisplayRate([60]) || p.playback.contentFps) throw Error('Stale seek cadence')
    await p.open(url + '/variable.mp4', { protocol: 'file' })
    if (p.playback.contentFps || p.picture.matchDisplayRate([120]))
      throw Error('Stale source cadence')
    return { hz: actual.refreshHz, median, dropped: actual.dropped, presented: actual.presented }
  }, base)
  console.log('Passed 24 fps clock, mode selection, speed and epoch changes', result)
}
