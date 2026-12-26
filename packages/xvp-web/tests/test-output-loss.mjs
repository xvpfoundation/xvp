export async function checkOutputLoss(page, base) {
  const title = base + '/movie.mp4'
  const supported = await page.evaluate(async (url) => {
    const p = window.player
    const original = AudioContext.prototype.setSinkId
    if (original) {
      AudioContext.prototype.setSinkId = function (...args) {
        window.routeContext = this
        return original.apply(this, args)
      }
    }
    await p.open(url, { protocol: 'file' })
    p.volume = 0
    try {
      await p.sound.setOutput('', { pauseOnLoss: true })
    } catch (error) {
      if (original && 'onsinkchange' in AudioContext.prototype) throw error
      if (p.playback.audioOutputLost || p.playback.state !== 'paused')
        throw Error('Unsupported output changed playback')
      return false
    } finally {
      if (original) AudioContext.prototype.setSinkId = original
    }
    return true
  }, title)
  if (!supported) {
    console.log('Skipped silent sink transition on unsupported Web Audio output')
    return
  }
  await page.click('#play')
  await page.waitForFunction(() => window.player.playback.currentTime > 0.25, null, {
    timeout: 4000,
  })
  await page.evaluate(async () => {
    const p = window.player
    let rejected = false
    try {
      await p.sound.setOutput('unavailable-xvp-device')
    } catch {
      rejected = true
    }
    if (!rejected || p.playback.state !== 'playing') throw Error('Invalid output changed playback')
    await window.routeContext.setSinkId({ type: 'none' })
  })
  await page.waitForFunction(
    () => window.player.playback.audioOutputLost && window.player.playback.state === 'paused',
    null,
    { timeout: 3000 },
  )
  await page.evaluate(async () => {
    const p = window.player
    const pos = p.playback.currentTime
    await p.sound.setOutput('', { pauseOnLoss: true })
    await new Promise((resolve) => setTimeout(resolve, 200))
    if (
      p.playback.audioOutputLost ||
      p.playback.currentTime !== pos ||
      p.playback.state !== 'paused'
    )
      throw Error('Unexpected resume')
    window.resume = pos
  })
  await page.click('#play')
  await page.waitForFunction(
    () => window.player.playback.currentTime > window.resume + 0.25,
    null,
    { timeout: 3000 },
  )
  await page.evaluate(async (url) => {
    const p = window.player
    await p.open(url, { protocol: 'file' })
    await window.routeContext.setSinkId({ type: 'none' })
  }, title)
  await page.click('#play')
  await page.waitForFunction(() => window.player.playback.currentTime > 0.25, null, {
    timeout: 3000,
  })
  await page.evaluate(async () => {
    const p = window.player
    if (p.playback.audioOutputLost || p.playback.state !== 'playing') throw Error('Stale route')
    p.pause()
    await p.sound.setOutput('')
    await p.shutdown()
  })
  console.log(
    'Passed Web Audio sink loss, failed output selection, explicit resume and replacement',
  )
}
