import assert from 'node:assert/strict'

export async function checkControls(page, base) {
  await page.evaluate(async (url) => {
    const p = window.player
    const stage = document.querySelector('#stage')
    stage.tabIndex = 0
    p.volume = 0
    await p.open(url, { protocol: 'file' })
    const toolbar = document.createElement('div')
    toolbar.style.cssText = 'display:grid;grid-template-columns:repeat(3,80px);gap:4px'
    toolbar.innerHTML =
      '<button data-xvp-focus id="first">First</button><button data-xvp-focus disabled>Off</button><button data-xvp-focus id="last">Play</button><button data-xvp-focus style="visibility:hidden">Hide</button><button data-xvp-focus aria-disabled="true">Busy</button><button data-xvp-focus id="below">Pause</button><input id="edit">'
    stage.append(toolbar)
    const labels = window.controlLabels('es-MX', { pause: 'Detener la reproducción' })
    if (
      !Object.isFrozen(labels) ||
      labels.language !== 'es' ||
      labels.position('0:02', '1:00') !== '0:02 de 1:00' ||
      window.controlLabels('fr-CA').fromLive('−0:05') !== '−0:05 par rapport au direct' ||
      window.controlLabels('unknown').language !== 'en'
    )
      throw Error('Label fallback failed')
    for (const override of [{ play: '' }, { position: 1 }, { constructor: 'bad' }]) {
      let failed = false
      try {
        window.controlLabels('fr', override)
      } catch {
        failed = true
      }
      if (!failed) throw Error('Invalid label accepted')
    }
    const last = document.querySelector('#last')
    p.subscribe((s) => {
      last.textContent = s.state === 'playing' ? labels.pause : labels.play
    })
    last.onclick = () => p.play()
    document.querySelector('#below').onclick = () => p.pause()
    const old = p.bindControls(stage, { keys: { KeyQ: 'toggle' } })
    window.unbind = p.bindControls(stage, {
      keys: { KeyB: 'toggle', KeyH: 'backward' },
      swipes: { right: 'forward' },
      directionalFocus: true,
    })
    old()
    let rejected = false
    try {
      p.bindControls(stage, { keys: { Tab: 'mute' } })
    } catch (e) {
      rejected = e instanceof RangeError
    }
    if (!rejected) throw Error('Tab capture allowed')
    stage.focus()
  }, base + '/movie.mp4')
  const active = () => page.evaluate(() => document.activeElement.id)
  const press = (key) => page.keyboard.press(key)
  // Playback snapshots are synchronous. Subscriber notifications arrive
  // on the next display refresh, which can run after the key event returns.
  const label = async (expected) => {
    await page.waitForFunction(
      (value) => document.querySelector('#last').innerText === value,
      expected,
      { timeout: 200 },
    )
  }
  const status = () => page.evaluate(() => window.player.playback.state)
  const paused = async () =>
    page.waitForFunction(() => window.player.playback.state === 'paused', null, { timeout: 5000 })
  const moving = () =>
    page.waitForFunction(
      () => window.player.playback.state === 'playing' && window.player.playback.currentTime > 0.15,
      null,
      { timeout: 5000 },
    )
  await press('q')
  await press('Shift+b')
  assert.equal(await status(), 'paused')
  await page.keyboard.down('b')
  await page.keyboard.down('b')
  await page.keyboard.up('b')
  await moving()
  await label('Detener la reproducción')
  await press('b')
  await paused()
  await label('Reproducir')
  const at = () => page.evaluate(() => window.player.playback.currentTime)
  const initial = await at()
  const box = await page.locator('#stage').boundingBox()
  async function swipe(dx, dy) {
    await page.mouse.move(box.x + 80, box.y + 55)
    await page.mouse.down()
    await page.mouse.move(box.x + 80 + dx, box.y + 55 + dy, { steps: 4 })
    await page.mouse.up()
  }
  await swipe(8, 0)
  await swipe(60, 60)
  assert.equal(await at(), initial)
  await swipe(100, 5)
  await page.waitForFunction(
    (t) => Math.abs(window.player.playback.currentTime - t) < 0.02,
    initial + 5,
    { timeout: 4000 },
  )
  await paused()
  await page.focus('#stage')
  await press('h')
  await page.waitForFunction(
    (t) => Math.abs(window.player.playback.currentTime - t) < 0.02,
    initial,
    { timeout: 4000 },
  )
  await paused()
  await page.focus('#edit')
  await page.keyboard.type('bqh')
  assert.equal(await page.inputValue('#edit'), 'bqh')
  assert.equal(await status(), 'paused')
  await page.focus('#first')
  await press('ArrowRight')
  assert.equal(await active(), 'last')
  await press('Enter')
  await moving()
  await press('ArrowDown')
  assert.equal(await active(), 'below')
  await press('Enter')
  await paused()
  await press('ArrowUp')
  await press('ArrowLeft')
  assert.equal(await active(), 'first')
  await page.evaluate(() => window.unbind())
  await press('ArrowRight')
  assert.equal(await active(), 'first')
  await page.focus('#stage')
  await press('b')
  assert.equal(await status(), 'paused')
  await page.evaluate(() => window.player.shutdown())
  console.log(
    'Passed focused remapping, swipe seeks, native text editing and four-way button navigation',
  )
}
