import assert from 'node:assert/strict'

/** Playback without a click. A browser then holds the audio clock and allows
 * muted pictures only. Page scripts of the test itself count as a click, so
 * this one starts by itself and reports through the console. */
export async function checkAutostart(browser, base, url) {
  const page = await browser.newPage()
  const report = page.waitForEvent('console', {
    predicate: (message) => message.text().startsWith('autostart '),
    timeout: 20000,
  })
  await page.addInitScript((source) => {
    const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
    addEventListener('load', async () => {
      try {
        // Hold every audio clock the way browsers do, until the test lets go.
        let allowed = false
        const held = new Set()
        const resume = AudioContext.prototype.resume
        const state = Object.getOwnPropertyDescriptor(BaseAudioContext.prototype, 'state')
        AudioContext.prototype.resume = function () {
          if (allowed) return resume.call(this)
          held.add(this)
          return this.suspend().then(() => new Promise(() => {}))
        }
        while (!window.createPlayer) await wait(20)
        const player = await window.createPlayer(document.querySelector('#stage'))
        const result = {}
        player.muted = true
        await player.open(source)
        const context = AudioContext.prototype
        let started = 0
        const create = context.createBufferSource
        context.createBufferSource = function () {
          started++
          return create.call(this)
        }
        player.play()
        await wait(2000)
        const { state: playing, currentTime, presented, dropped } = player.playback
        Object.assign(result, { playing, currentTime, presented, dropped, started })
        player.pause()
        await wait(100)
        const at = player.currentTime
        await wait(300)
        result.drift = player.currentTime - at
        player.play()
        await wait(500)
        // Only a real click lets the browser start its audio clock.
        const clicked = new Promise((resolve) => addEventListener('click', resolve, { once: true }))
        console.log('autostart-click')
        await clicked
        allowed = true
        // A click can start the audio clock while the player is still muted.
        player.pause()
        player.play()
        await wait(500)
        const from = player.currentTime
        const since = performance.now()
        await wait(1000)
        result.speed = (player.currentTime - from) / ((performance.now() - since) / 1000)
        const before = player.currentTime
        player.muted = false
        await wait(1200)
        result.joined = player.currentTime - before
        result.sounds = started
        result.clock = [...held].some((c) => state.get.call(c) === 'running')
        result.last = player.state
        await player.shutdown()
        console.log('autostart ' + JSON.stringify(result))
      } catch (error) {
        console.log('autostart ' + JSON.stringify({ error: String(error?.stack ?? error) }))
      }
    })
  }, url)
  const click = page.waitForEvent('console', {
    predicate: (message) => message.text() === 'autostart-click',
    timeout: 20000,
  })
  // A failure before the click arrives through the report.
  click.catch(() => {})
  await page.goto(base)
  await Promise.race([click.then(() => page.mouse.click(5, 5)), report])
  const result = JSON.parse((await report).text().slice('autostart '.length))
  const told = JSON.stringify(result)
  assert.equal(result.playing, 'playing', told)
  assert.ok(result.currentTime > 1 && result.presented > 20 && !result.dropped, told)
  assert.equal(result.started, 0, 'Sound piled up behind a held clock ' + told)
  assert.ok(result.drift === 0, told)
  assert.ok(result.speed > 0.9 && result.speed < 1.1, 'Two clocks added up ' + told)
  assert.ok(result.last === 'playing' && result.joined > 0.6 && result.joined < 1.6, told)
  assert.ok(result.sounds > 0 && result.clock, 'Sound never joined ' + told)
  await page.close()
  console.log('Passed muted playback without a click, pause, and sound on unmute')
}

/** A sound device can take seconds to start, as over Bluetooth or on a busy
 * computer. Playback the viewer asked for has to wait for it. */
export async function checkSlowSound(browser, base, url) {
  const page = await browser.newPage()
  await page.goto(base)
  await page.waitForFunction(() => window.createPlayer)
  // Page scripts of the test count as the viewer's click.
  const states = await page.evaluate(async (source) => {
    const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
    const resume = AudioContext.prototype.resume
    AudioContext.prototype.resume = async function () {
      await this.suspend()
      await wait(3600)
      return resume.call(this)
    }
    const player = await window.createPlayer(document.querySelector('#stage'))
    try {
      await player.open(source)
      player.play()
      await wait(3300)
      const { state, message } = player.playback
      await wait(1700)
      const { state: later, message: cleared, currentTime } = player.playback
      return {
        active: navigator.userActivation?.hasBeenActive,
        state,
        message,
        later,
        cleared,
        currentTime,
      }
    } finally {
      AudioContext.prototype.resume = resume
      await player.shutdown()
    }
  }, url)
  const told = JSON.stringify(states)
  assert.equal(states.state, 'buffering', 'Playback gave up on slow sound ' + told)
  assert.ok(states.message, told)
  assert.ok(states.later === 'playing' && states.currentTime > 0.3 && !states.cleared, told)
  await page.close()
  console.log('Passed playback after a sound device that starts slowly')
}
