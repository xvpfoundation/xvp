import { ask, expect, prepare, seek, test, toggle } from './browser.mjs'

// The controls of the player, with the sample of the test page. What the element offers to a
// page is in element.spec.mjs.
const tracks = 'testdata/Tracks.mkv'
const state = (page) => page.locator('#state')
const position = (page) => ask(page, (player) => player.currentTime)
const menuOf = (page) => page.locator('#menu')
/** A place on the picture without a button. */
const corner = { position: { x: 40, y: 90 } }

async function open(page, path = '/') {
  await page.goto(path)
  await page.locator('#stats').click()
  await expect(state(page)).toHaveText('paused')
  await expect(page.locator('#duration')).toHaveText('1:00')
}
/** Open the settings at one of their pages. */
async function settings(page, ...names) {
  await page.locator('#stage').hover(corner)
  await page.locator('#settings').click()
  for (const name of names) await menuOf(page).getByRole('menuitem', { name }).click()
}
/** Load an address the way the dialog of the test page does. */
const load = (page, path) =>
  page.evaluate((address) => {
    const input = document.querySelector('#url')
    input.value = new URL(address, location.href).href
    input.form.requestSubmit()
  }, path)

test('the settings menu works from the keyboard and returns the focus', async ({ page }) => {
  await open(page)
  const gear = page.getByRole('button', { name: 'Settings', exact: true })
  const menu = page.getByRole('menu')
  const row = (name) => menu.getByRole('menuitem', { name })
  await gear.press('Enter')
  await expect(gear).toHaveAttribute('aria-expanded', 'true')
  await expect(row(/^Playback speed/)).toBeFocused()
  await page.keyboard.press('ArrowRight')
  await expect(menu.getByRole('menuitemradio', { name: 'Normal' })).toBeFocused()
  await page.keyboard.press('ArrowDown')
  await page.keyboard.press('Enter')
  await expect(menu).toBeHidden()
  await expect(gear).toBeFocused()
  expect(await ask(page, ({ player }) => player.playbackRate)).toBe(1.25)

  await gear.press('Enter')
  await expect(row(/^Playback speed/)).toBeFocused()
  await expect(row(/^Playback speed/)).toContainText('1.25×')
  await page.keyboard.press('End')
  await expect(row('More')).toBeFocused()
  // Typing a letter moves to the next row that starts with it.
  await page.keyboard.press('s')
  await expect(row(/^Sound/)).toBeFocused()
  await page.keyboard.press('s')
  await expect(row(/^Subtitles/)).toBeFocused()
  await page.keyboard.press('m')
  await page.keyboard.press('ArrowRight')
  await expect(menu.getByRole('menuitemcheckbox', { name: 'Loop' })).toBeFocused()
  await page.keyboard.press('ArrowLeft')
  await expect(row('More')).toBeFocused()
  await page.keyboard.press('Escape')
  await expect(menu).toBeHidden()
  await expect(gear).toBeFocused()
  await expect(state(page)).toHaveText('paused')
})

test('the settings menu and the selectors of the page agree', async ({ page }) => {
  await open(page)
  const menu = menuOf(page)
  await settings(page, /^Subtitles/)
  await menu.getByRole('menuitemradio', { name: 'العربية' }).click()
  await expect(menu).toBeHidden()
  await expect(page.locator('#text-track option:checked')).toHaveText('العربية')
  await page.locator('#text-track').selectOption('')
  await expect(page.locator('#cc')).toHaveAttribute('aria-pressed', 'false')
  await settings(page)
  await expect(menu.getByRole('menuitem', { name: /^Subtitles/ })).toContainText('Off')
  await menu.getByRole('menuitem', { name: 'Chapters' }).click()
  await menu.getByRole('menuitem', { name: /missing note/i }).click()
  await expect(page.locator('#chapter-now')).toHaveText('The missing note')
  expect(await position(page)).toBeGreaterThan(20)
  await settings(page, /^Sound/)
  await menu.getByRole('menuitemradio', { name: 'Sea and signals' }).click()
  await expect(page.locator('#audio-track option:checked')).toHaveText('Sea and signals · AAC')
})

test('About lists the version, engine and licenses, and copies a report', async ({
  page,
  browserName,
}) => {
  await open(page)
  const opener = page.getByRole('button', { name: 'About XVP' })
  await opener.press('Enter')
  const about = page.getByRole('dialog', { name: 'About XVP' })
  await expect(about).toBeVisible()
  await expect(about.locator('#about-version')).toHaveText(/^\d+\.\d+\.\d+$/)
  await expect(about.locator('#about-engine')).toContainText('WebAssembly')
  await expect(about.locator('#about-decoder')).toHaveText(
    await page.locator('#decoder').textContent(),
  )
  const notices = about.getByRole('link', { name: 'Open source licenses' })
  expect((await page.request.get(await notices.getAttribute('href'))).ok()).toBe(true)
  if (browserName === 'chromium') {
    await page.context().grantPermissions(['clipboard-read', 'clipboard-write'])
    await about.getByRole('button', { name: 'Copy details' }).click()
    await expect(about.locator('#about-copy')).toHaveText('Copied')
    expect(await page.evaluate(() => navigator.clipboard.readText())).toMatch(/^XVP \d/)
  }
  // Playback keys belong to the page behind the dialog.
  await page.keyboard.press('m')
  await expect(page.locator('#mute')).toHaveAccessibleName('Mute')
  await page.keyboard.press('Escape')
  await expect(about).toBeHidden()
  await expect(opener).toBeFocused()
})

test('the list of shortcuts gives the focus back to the gear', async ({ page }) => {
  await open(page)
  const gear = page.locator('#settings')
  await gear.press('Enter')
  await page.getByRole('menuitem', { name: 'More' }).press('Enter')
  await page.getByRole('menuitem', { name: 'Keyboard shortcuts' }).press('Enter')
  const list = page.getByRole('dialog', { name: 'Keyboard shortcuts' })
  await expect(list).toContainText('Jump to')
  await page.keyboard.press('m')
  await expect(page.locator('#mute')).toHaveAccessibleName('Mute')
  await page.keyboard.press('Escape')
  await expect(list).toBeHidden()
  await expect(gear).toBeFocused()
  await expect(state(page)).toHaveText('paused')
})

for (const film of ['Bilingual.mkv', 'Bilingual.mp4']) {
  test(`two languages in ${film} stay together after a seek`, async ({ page }) => {
    await open(page)
    await page.locator('#file').setInputFiles('testdata/' + film)
    await expect(page.locator('#name')).toHaveText(film)
    await ask(page, ({ player }) => {
      player.pause()
      player.subtitles.select(player.subtitles.list[0].index)
    })
    const overlay = page.locator('[data-xvp-captions]')
    await expect(overlay).toHaveText('One')
    await settings(page, /^Subtitles/, /^Second language/)
    const choices = menuOf(page).getByRole('menuitemradio')
    await expect(choices).toHaveCount(2)
    await choices.last().click()
    await expect(overlay).toHaveText('OneEins')
    const lines = await overlay
      .locator('span')
      .evaluateAll((spans) => spans.map((span) => span.getBoundingClientRect().toJSON()))
    expect(lines[1].bottom).toBeLessThanOrEqual(lines[0].top)
    expect(
      await ask(page, ({ player }) =>
        player.playback.activeCues.map((cue) => [cue.text, Boolean(cue.secondary)]),
      ),
    ).toEqual([
      ['One', false],
      ['Eins', true],
    ])
    await seek(page, 3.5)
    await expect(overlay).toHaveText('TwoZwei')
    await page.keyboard.press('c')
    await expect(overlay).toBeEmpty()
    await page.keyboard.press('c')
    await expect(overlay).toHaveText('TwoZwei')
    await settings(page, /^Subtitles/, /^Second language/)
    await choices.first().click()
    await expect(overlay).toHaveText('Two')
  })
}

test('subtitles from a file turn on and off like any other', async ({ page }) => {
  await open(page)
  const menu = menuOf(page)
  const overlay = page.locator('[data-xvp-captions]')
  const add = (name, body) =>
    page
      .locator('xvp-player input[type=file]')
      .setInputFiles({ name, mimeType: 'text/plain', buffer: Buffer.from(body) })
  await page.locator('#text-track').selectOption('')
  await add('mine.srt', '1\n00:00:00,000 --> 00:00:50,000\nMine\n')
  await expect(overlay).toHaveText('Mine')
  await expect(page.locator('#cc')).toHaveAttribute('aria-pressed', 'true')
  await settings(page)
  await expect(menu.getByRole('menuitem', { name: /^Subtitles/ })).toContainText('mine')
  await menu.getByRole('menuitem', { name: /^Subtitles/ }).click()
  await expect(menu.getByRole('menuitemradio', { name: 'mine' })).toBeChecked()
  await menu.getByRole('menuitemradio', { name: 'Off' }).click()
  await expect(overlay).toBeEmpty()
  await expect(page.locator('#cc')).toHaveAttribute('aria-pressed', 'false')
  await settings(page, /^Subtitles/)
  await menu.getByRole('menuitemradio', { name: 'mine' }).click()
  await expect(overlay).toHaveText('Mine')
  await page.keyboard.press('c')
  await expect(overlay).toBeEmpty()
  await page.keyboard.press('c')
  await expect(overlay).toHaveText('Mine')

  // A file that nobody can read says so on the picture, and the old text stays.
  await add('broken.srt', 'nothing to see')
  await expect(page.locator('#bump')).toHaveText('These subtitles can’t be read.')
  await expect(overlay).toHaveText('Mine')
  await settings(page, /^Subtitles/)
  await expect(menu.getByRole('menuitemradio', { name: 'broken' })).toHaveCount(0)
})

test('subtitles look the way the viewer wants, also after a reload', async ({ page }) => {
  await open(page)
  const menu = menuOf(page)
  const cue = page.locator('[data-xvp-captions] span')
  await seek(page, 1)
  await expect(cue).toBeVisible()
  const size = () => cue.evaluate((node) => parseFloat(getComputedStyle(node).fontSize))
  const before = await size()
  await settings(page, /^Subtitles/)
  await menu.getByRole('menuitem', { name: 'Size + 100%' }).click()
  await menu.getByRole('menuitem', { name: 'Size + 125%' }).click()
  await expect.poll(size).toBeGreaterThan(before * 1.3)
  await menu.getByRole('menuitem', { name: /^Color/ }).click()
  await menu.getByRole('menuitemradio', { name: 'Yellow' }).click()
  const color = () => cue.evaluate((node) => getComputedStyle(node).color)
  const yellow = await color()
  expect(yellow).not.toBe('rgb(255, 255, 255)')
  const larger = await size()

  await page.reload()
  await expect(page.locator('#duration')).toHaveText('1:00')
  await seek(page, 1)
  await expect(cue).toBeVisible()
  await expect.poll(size).toBeCloseTo(larger, 0)
  expect(await color()).toBe(yellow)
})

test('a press that closes the menu does not start playback', async ({ page }) => {
  await open(page)
  const surface = page.locator('#surface')
  await settings(page)
  await expect(menuOf(page)).toBeVisible()
  await surface.click(corner)
  await expect(menuOf(page)).toBeHidden()
  await page.waitForTimeout(200)
  await expect(state(page)).toHaveText('paused')
  await surface.click(corner)
  await expect(state(page)).toHaveText('playing')
  await surface.click(corner)
  await expect(state(page)).toHaveText('paused')

  // The next key press counts, though.
  await settings(page)
  await surface.click(corner)
  await expect(menuOf(page)).toBeHidden()
  await page.keyboard.press('Space')
  await expect(state(page)).toHaveText('playing')
})

test('the speed keys stop at quarter speed and triple speed', async ({ page }) => {
  await open(page)
  const speed = () => ask(page, ({ player }) => player.playbackRate)
  for (let i = 0; i < 5; i++) await page.keyboard.press('Shift+<')
  expect(await speed()).toBe(0.25)
  for (let i = 0; i < 12; i++) await page.keyboard.press('Shift+>')
  expect(await speed()).toBe(3)
  await expect(page.locator('#bump')).toHaveText('3×')
})

test('the usual player keys skip, step, jump and change speed', async ({ page }) => {
  await open(page)
  const speed = () => ask(page, ({ player }) => player.playbackRate)
  const current = page.locator('#current')
  await page.keyboard.press('l')
  await expect(current).toHaveText('0:10')
  await page.keyboard.press('j')
  await expect(current).toHaveText('0:00')
  await page.keyboard.press('5')
  await expect(current).toHaveText('0:30')
  await expect(state(page)).toHaveText('paused')
  const before = await position(page)
  await page.keyboard.press('.')
  await expect.poll(() => position(page)).toBeGreaterThan(before)
  expect((await position(page)) - before).toBeLessThan(0.1)
  await page.keyboard.press('Shift+>')
  expect(await speed()).toBe(1.25)
  await expect(page.locator('#bump')).toHaveText('1.25×')
  await page.keyboard.press('Shift+<')
  expect(await speed()).toBe(1)
  const cc = page.locator('#cc')
  await expect(cc).toHaveAttribute('aria-pressed', 'true')
  await page.keyboard.press('c')
  await expect(page.locator('#text-track')).toHaveValue('')
  await expect(cc).toHaveAttribute('aria-pressed', 'false')
  await page.keyboard.press('c')
  await expect(page.locator('#text-track option:checked')).toHaveText('English')
  // Presses in a row add up.
  await page.keyboard.press('l')
  await page.keyboard.press('l')
  await expect(page.locator('#bump')).toHaveText('20 s')
  await page.keyboard.press('Shift+?')
  await expect(page.getByRole('dialog')).toContainText('Jump to')
})

test('arrows on the seek bar and the volume move in usable steps', async ({ page }) => {
  await open(page)
  const current = page.locator('#current')
  await page.locator('#seek').focus()
  await page.keyboard.press('ArrowRight')
  await expect(current).toHaveText('0:05')
  await page.keyboard.press('ArrowUp')
  await expect(current).toHaveText('0:10')
  await page.keyboard.press('ArrowLeft')
  await expect(current).toHaveText('0:05')
  const volume = page.locator('#volume')
  await volume.focus()
  const level = Number(await volume.inputValue())
  await page.keyboard.press('ArrowLeft')
  expect(Number(await volume.inputValue())).toBeCloseTo(level - 0.05, 2)
  await page.keyboard.press('ArrowUp')
  expect(Number(await volume.inputValue())).toBeCloseTo(level, 2)
  await expect(current).toHaveText('0:05')
})

test('the seek bar previews the picture, chapter and time under the pointer', async ({ page }) => {
  await open(page)
  await expect(page.locator('#marks i')).toHaveCount(4)
  const bar = await page.locator('#seek').boundingBox()
  const stage = await page.locator('#stage').boundingBox()
  const peek = page.locator('#peek')
  await page.mouse.move(bar.x + bar.width / 2, bar.y + bar.height / 2)
  // WebKit gives the place of a pointer in whole pixels.
  await expect(peek).toContainText(/0:(29|30)/)
  await expect(peek).toContainText('The missing note')
  await expect(peek.locator('canvas')).toBeVisible()
  const colors = await peek.locator('canvas').evaluate((canvas) => {
    const { data } = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height)
    return new Set(Array.from({ length: 200 }, (_, i) => data[i * 4 * 97] >> 4)).size
  })
  expect(colors).toBeGreaterThan(3)
  // Several pointer positions can name the same thumbnail. Keep its backing store.
  const resets = await peek.locator('canvas').evaluate((canvas) => {
    const observer = new MutationObserver(() => {})
    observer.observe(canvas, { attributes: true, attributeFilter: ['width', 'height'] })
    const rail = canvas.getRootNode().querySelector('#timeline')
    const { left, width } = rail.getBoundingClientRect()
    for (let at = 0; at < 12; at++)
      rail.dispatchEvent(
        new PointerEvent('pointermove', { pointerType: 'mouse', clientX: left + width / 2 }),
      )
    const changes = observer.takeRecords().length
    observer.disconnect()
    return changes
  })
  expect(resets).toBe(0)
  for (const x of [bar.x + 1, bar.x + bar.width - 1]) {
    await page.mouse.move(x, bar.y + bar.height / 2)
    const box = await peek.boundingBox()
    expect(box.x).toBeGreaterThanOrEqual(stage.x)
    expect(box.x + box.width).toBeLessThanOrEqual(stage.x + stage.width)
  }
  // Looking around must not move playback.
  await expect(page.locator('#current')).toHaveText('0:00')
  await page.mouse.move(bar.x, stage.y + 20)
  await expect(peek).toBeHidden()
})

test('the controls leave a playing picture alone and return with the pointer', async ({ page }) => {
  await open(page)
  const stage = page.locator('#stage')
  await page.locator('#start').click()
  await expect(state(page)).toHaveText('playing')
  await expect(stage).toHaveClass(/idle/, { timeout: 6000 })
  await expect(page.locator('#bottom')).toHaveCSS('opacity', '0')
  await expect(stage).toHaveCSS('cursor', 'none')
  await stage.hover(corner)
  await expect(page.locator('#bottom')).toHaveCSS('opacity', '1')
  // They stay under a resting pointer, and while the video is paused.
  await page.locator('#play').hover()
  await page.waitForTimeout(3200)
  await expect(stage).toHaveClass(/shown/)
  await page.keyboard.press('k')
  await stage.hover(corner)
  await page.waitForTimeout(3200)
  await expect(stage).toHaveClass(/shown/)
})

test('taps show the controls, skip at the sides and hold to play fast', async ({ browser }) => {
  const page = await browser.newPage({ hasTouch: true, viewport: { width: 390, height: 780 } })
  await prepare(page)
  try {
    await open(page)
    const stage = page.locator('#stage')
    await stage.scrollIntoViewIfNeeded()
    const box = await page.locator('#surface').boundingBox()
    const at = (x) => [box.x + box.width * x, box.y + box.height * 0.3]
    // Before the first start, there is only the picture and one button.
    await expect(page.locator('#controls')).toBeHidden()
    await page.locator('#start').tap()
    await expect(state(page)).toHaveText('playing')
    await expect(stage).toHaveClass(/idle/, { timeout: 6000 })
    await page.touchscreen.tap(...at(0.5))
    await expect(stage).toHaveClass(/shown/)
    await expect(state(page)).toHaveText('playing')
    await page.touchscreen.tap(...at(0.5))
    await expect(stage).toHaveClass(/idle/)
    const before = await position(page)
    await page.touchscreen.tap(...at(0.9))
    await page.touchscreen.tap(...at(0.9))
    await expect.poll(() => position(page)).toBeGreaterThan(before + 9)
    await expect(state(page)).toHaveText('playing')
    await expect(page.locator('#bump')).toHaveText('10 s')

    const speed = () => ask(page, ({ player }) => player.playbackRate)
    const [clientX, clientY] = at(0.5)
    const finger = { pointerId: 9, pointerType: 'touch', isPrimary: true, clientX, clientY }
    await page.locator('#surface').evaluate((surface, event) => {
      // Only a real finger can be captured.
      surface.setPointerCapture = () => {}
      const send = (type) =>
        surface.dispatchEvent(new PointerEvent(type, { ...event, bubbles: true, composed: true }))
      send('pointerdown')
      window.lift = () => send('pointerup')
    }, finger)
    await expect.poll(speed).toBe(2)
    expect(await ask(page, (player) => player.playbackRate)).toBe(2)
    await expect(page.locator('#bump')).toHaveText('2×')
    await page.evaluate(() => window.lift())
    await expect.poll(speed).toBe(1)
    await expect(state(page)).toHaveText('playing')
  } finally {
    await page.close()
  }
})

test('a tap that shows the controls presses none of them', async ({ browser }) => {
  const page = await browser.newPage({ hasTouch: true, viewport: { width: 390, height: 780 } })
  await prepare(page)
  try {
    await open(page)
    await page.locator('#start').tap()
    await expect(state(page)).toHaveText('playing')
    const stage = page.locator('#stage')
    // Buttons and the timeline lie where the finger comes down.
    for (const id of ['play', 'seek', 'settings', 'full']) {
      const { x, y, width, height } = await page.locator('#' + id).boundingBox()
      await expect(stage).toHaveClass(/idle/, { timeout: 8000 })
      const before = await position(page)
      await page.touchscreen.tap(x + width / 2, y + height / 2)
      await expect(stage).toHaveClass(/shown/)
      await page.waitForTimeout(100)
      expect(await position(page), id).toBeLessThan(before + 3)
      await expect(state(page)).toHaveText('playing')
      await expect(menuOf(page)).toBeHidden()
      await expect(page.locator('#stage:fullscreen')).toHaveCount(0)
    }
  } finally {
    await page.close()
  }
})

test('the sign of the floating window leaves the middle to the buttons', async ({
  browser,
  browserName,
}) => {
  const page = await browser.newPage({ hasTouch: true, viewport: { width: 390, height: 780 } })
  await prepare(page)
  try {
    await open(page)
    // Playwright's WebKit offers the window, and then opens it for no video at all.
    test.skip(
      browserName === 'webkit' || !(await page.evaluate(() => document.pictureInPictureEnabled)),
      'This browser has no floating window.',
    )
    await page.locator('#start').tap()
    await expect(state(page)).toHaveText('playing')
    await page.locator('#play').tap()
    await expect(state(page)).toHaveText('paused')
    await page.locator('#pip').tap()
    const icon = page.locator('#away svg')
    const words = page.locator('#away span')
    await expect(words).toBeVisible()
    await expect(icon).toHaveCSS('opacity', '0')
    // Below the buttons a small player has no room for the words.
    await expect(words).toHaveCSS('opacity', '0')
    await page.setViewportSize({ width: 1000, height: 780 })
    await expect(words).toHaveCSS('opacity', '1')
    const [text, button, time] = await Promise.all(
      [words, page.locator('#play'), page.locator('#time')].map((part) => part.boundingBox()),
    )
    expect(text.y).toBeGreaterThan(button.y + button.height)
    expect(text.y + text.height).toBeLessThan(time.y)
    await page.locator('#play').tap()
    await expect(page.locator('#stage')).toHaveClass(/idle/, { timeout: 8000 })
    await expect(icon).toHaveCSS('opacity', '1')
  } finally {
    await page.close()
  }
})

test('play and the arrows wait for a source that opens', async ({ page }) => {
  await open(page)
  let broken = false
  let gate = Promise.withResolvers()
  await page.route('**/slow.mp4', async (route) => {
    if (broken) return route.fulfill({ status: 403 })
    await gate.promise
    await route.continue({ url: new URL('/night-signal.mp4', page.url()).href })
  })
  await load(page, '/slow.mp4')
  const play = page.locator('#play')
  await expect(state(page)).toHaveText('loading')
  await toggle(page)
  await expect(play).toHaveAccessibleName('Pause')
  await page.keyboard.press('k')
  await expect(play).toHaveAccessibleName('Play')
  await page.keyboard.press('k')
  gate.resolve()
  await expect(state(page)).toHaveText('playing')

  // The place is known only once the film is open again.
  await page.keyboard.press('k')
  await expect(state(page)).toHaveText('paused')
  broken = true
  await seek(page, 48)
  const retry = page.getByRole('button', { name: 'Try again' })
  await expect(retry).toBeVisible({ timeout: 20000 })
  broken = false
  gate = Promise.withResolvers()
  await retry.click()
  await expect(state(page)).toHaveText('loading')
  await page.keyboard.press('ArrowRight')
  gate.resolve()
  await expect(state(page)).toHaveText('playing')
  await expect.poll(() => position(page)).toBeGreaterThan(52.9)
})

test('a failed source offers a retry that continues from the same place', async ({ page }) => {
  test.slow()
  await open(page)
  let broken = true
  await page.route('**/retry.mp4', (route) =>
    broken
      ? route.fulfill({ status: 403 })
      : route.continue({ url: new URL('/night-signal.mp4', page.url()).href }),
  )
  await load(page, '/retry.mp4')
  const retry = page.getByRole('button', { name: 'Try again' })
  await expect(retry).toBeVisible({ timeout: 20000 })
  await expect(page.locator('#status')).toHaveText('The server did not deliver this video.')
  await expect(page.locator('#audio-warning')).toContainText('403')
  // The menu keeps only what helps without a video.
  await settings(page)
  await expect(page.getByRole('menuitem', { name: 'More' })).toBeVisible()
  await expect(page.getByRole('menuitem', { name: /^Playback speed/ })).toHaveCount(0)
  await page.keyboard.press('Escape')
  broken = false
  await retry.click()
  await expect(state(page)).toHaveText('playing')
  await expect(retry).toBeHidden()

  // The same when the server refuses a read partway through.
  await page.keyboard.press('k')
  await expect(state(page)).toHaveText('paused')
  broken = true
  await seek(page, 48)
  await expect(retry).toBeVisible()
  broken = false
  // From the keyboard the focus moves on to the button that takes over.
  await retry.press('Enter')
  await expect(state(page)).toHaveText('playing')
  await expect.poll(() => position(page)).toBeGreaterThan(48)
  await expect(page.locator('#play')).toBeFocused()
})

test('a damaged SoundFont is refused and a good one is announced', async ({ page }) => {
  await open(page)
  const font = Buffer.concat([Buffer.from('RIFF'), Buffer.from([4, 0, 0, 0]), Buffer.from('sfbk')])
  const choose = (name, buffer) =>
    page.locator('#file').setInputFiles({ name, mimeType: 'audio/x-soundfont', buffer })
  await choose('piano.sf2', font)
  await expect(page.locator('#audio-warning')).toHaveText('MIDI files now play with piano.sf2.')
  font.writeUInt32LE(4096, 4)
  await choose('cut.sf2', font)
  await expect(page.locator('#bump')).toHaveText('This SoundFont is incomplete.')
})

test('the volume is remembered and loop plays again', async ({ page }) => {
  await open(page)
  const volume = page.locator('#volume')
  await page.keyboard.press('ArrowDown')
  await page.keyboard.press('ArrowDown')
  const level = await volume.inputValue()
  await page.reload()
  await expect(state(page)).toHaveText('paused')
  await expect(volume).toHaveValue(level)
  await page.keyboard.press('m')
  await page.reload()
  await expect(state(page)).toHaveText('paused')
  await expect(page.locator('#mute')).toHaveAccessibleName('Unmute')
  await page.keyboard.press('m')
  await expect(volume).toHaveValue(level)

  await page.locator('#file').setInputFiles(tracks)
  await expect(page.locator('#duration')).not.toHaveText('1:00')
  await expect(state(page)).toHaveText('paused')
  await settings(page, 'More')
  await page.getByRole('menuitemcheckbox', { name: 'Loop' }).click()
  await page.keyboard.press('Escape')
  await seek(page, await ask(page, ({ duration }) => duration - 1))
  await toggle(page)
  await expect(state(page)).toHaveText('playing')
  await expect.poll(() => position(page), { timeout: 10000 }).toBeLessThan(1)
  await expect(state(page)).toHaveText('playing')
})

test('fullscreen shows the title and keeps the statistics on the picture', async ({ page }) => {
  await open(page)
  await settings(page, 'More')
  await page.getByRole('menuitemcheckbox', { name: 'Statistics' }).click()
  await page.keyboard.press('Escape')
  const statistics = page.locator('#metrics')
  await expect(statistics).toContainText('1920 × 1080')
  await page.locator('#full').click()
  await expect(page.locator('#stage:fullscreen')).toBeVisible()
  await expect(page.locator('#heading')).toHaveText('Night Signal')
  await expect(statistics).toBeVisible()
  await page.locator('#settings').click()
  await expect(menuOf(page)).toBeVisible()
  // Escape would leave fullscreen too.
  await page.locator('#settings').click()
  await expect(menuOf(page)).toBeHidden()
  await page.locator('#full').click()
  await expect(page.locator('#stage:fullscreen')).toHaveCount(0)
  await expect(statistics).toBeVisible()
  // A double click does the same as the button, and does not pause.
  await toggle(page)
  await page.locator('#surface').dblclick({ position: { x: 600, y: 120 } })
  await expect(page.locator('#stage:fullscreen')).toBeVisible()
  await expect(state(page)).toHaveText('playing')
  await page.keyboard.press('f')
  await expect(page.locator('#stage:fullscreen')).toHaveCount(0)
})

test('a phone without fullscreen elements gets the whole window instead', async ({ browser }) => {
  const page = await browser.newPage({ hasTouch: true, viewport: { width: 390, height: 780 } })
  await prepare(page)
  try {
    await page.addInitScript(() =>
      Object.defineProperty(Document.prototype, 'fullscreenEnabled', { get: () => false }),
    )
    await open(page)
    const stage = page.locator('#stage')
    await stage.scrollIntoViewIfNeeded()
    const place = () => stage.boundingBox()
    const before = await place()
    await page.locator('#start').tap()
    await expect(state(page)).toHaveText('playing')
    await page.locator('#play').tap()
    await page.locator('#full').tap()
    await expect.poll(place).toEqual({ x: 0, y: 0, width: 390, height: 780 })
    // It follows a turn, and the settings stay above the picture and close before it does.
    await page.setViewportSize({ width: 780, height: 390 })
    await expect.poll(place).toEqual({ x: 0, y: 0, width: 780, height: 390 })
    await page.setViewportSize({ width: 390, height: 780 })
    await page.locator('#settings').tap()
    await expect(menuOf(page)).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(menuOf(page)).toBeHidden()
    await expect(stage).toHaveClass(/filled/)
    await page.keyboard.press('Escape')
    await expect(stage).not.toHaveClass(/filled/)
    await expect(page.locator('#blank')).toHaveCount(0)
    expect(await place()).toEqual(before)
  } finally {
    await page.close()
  }
})

test('the screen stays awake only while a picture plays', async ({ page }) => {
  await page.addInitScript(() => {
    window.locks = []
    Object.defineProperty(navigator, 'wakeLock', {
      value: {
        async request(type) {
          const lock = Object.assign(new EventTarget(), {
            type,
            released: false,
            async release() {
              this.released = true
              this.dispatchEvent(new Event('release'))
            },
          })
          window.locks.push(lock)
          return lock
        },
      },
    })
  })
  await open(page)
  const held = () => page.evaluate(() => window.locks.filter((lock) => !lock.released).length)
  expect(await held()).toBe(0)
  await toggle(page)
  await expect.poll(held).toBe(1)
  await page.keyboard.press('k')
  await expect(state(page)).toHaveText('paused')
  await expect.poll(held).toBe(0)
})

test('the controls speak the page language', async ({ page }) => {
  await page.goto('/?lang=ar-EG')
  await expect(page.locator('#duration')).toHaveText('1:00')
  await expect(page.locator('#stage')).toHaveAttribute('lang', 'ar')
  await page.locator('#stage').hover(corner)
  await page.getByRole('button', { name: 'الإعدادات' }).click()
  const menu = page.getByRole('menu')
  await expect(menu.getByRole('menuitem', { name: /^سرعة التشغيل/ })).toBeVisible()
  await expect(menu.getByRole('menuitem', { name: /^الترجمة/ })).toBeVisible()
  await expect(menu).toHaveCSS('direction', 'rtl')
  const more = menu.getByRole('menuitem', { name: 'المزيد' })
  await more.focus()
  await page.keyboard.press('ArrowLeft')
  await expect(menu.getByText('اختصارات لوحة المفاتيح')).toBeVisible()
  const statistics = menu.getByRole('menuitemcheckbox').last()
  await statistics.click()
  await expect(statistics).toHaveAttribute('aria-checked', 'true')
  await expect
    .poll(() =>
      statistics
        .locator('.switch')
        .evaluate((element) => getComputedStyle(element, '::before').translate),
    )
    .toBe('-14px')
  await statistics.click()
  await page.keyboard.press('ArrowRight')
  await expect(more).toBeFocused()
  await more.click()
  await menu.getByRole('menuitem', { name: 'اختصارات لوحة المفاتيح' }).click()
  await expect(page.getByRole('dialog', { name: 'اختصارات لوحة المفاتيح' })).toContainText(
    'مفتاح المسافة',
  )
})

test('touch controls, captions and settings stay in reach through rotation', async ({
  browser,
}) => {
  const page = await browser.newPage({ hasTouch: true, viewport: { width: 320, height: 640 } })
  await prepare(page)
  try {
    await open(page)
    // Opening Stats can scroll the top of the player offscreen. Bring it back before comparing
    // positions, so that a tap on the picture does not scroll the page.
    await page.locator('#stage').scrollIntoViewIfNeeded()
    await page.locator('#start').tap()
    await expect(state(page)).toHaveText('playing')
    await page.locator('#play').tap()
    await expect(state(page)).toHaveText('paused')
    const positions = () =>
      page.locator('#controls button:visible').evaluateAll((buttons) =>
        buttons.map((button) => {
          const { x, y } = button.getBoundingClientRect()
          return [button.id, Math.round(x), Math.round(y)]
        }),
      )
    const paused = await positions()
    const start = await position(page)
    await page.locator('#forward-ten').tap()
    await expect.poll(() => position(page)).toBeCloseTo(start + 10, 0)
    await page.locator('#back-ten').tap()
    await expect.poll(() => position(page)).toBeCloseTo(start, 0)
    // Playing moves no button from under the thumb.
    await page.locator('#play').tap()
    await expect(state(page)).toHaveText('playing')
    expect(await positions()).toEqual(paused)
    await page.locator('#play').tap()
    await expect(state(page)).toHaveText('paused')
    const rail = await page.locator('#seek').boundingBox()
    await page.locator('#seek').tap({ position: { x: rail.width / 2, y: rail.height / 2 } })
    await expect.poll(() => position(page)).toBeCloseTo(30, 0)

    await page.locator('#settings').tap()
    const menu = page.getByRole('menu')
    await expect(menu).toBeVisible()
    // Upright it is a sheet at the lower edge, and beside the picture on a phone on its side.
    await expect
      .poll(async () => {
        const { width, y, height } = await menu.boundingBox()
        return [width, Math.round(y + height)]
      })
      .toEqual([320, 640])
    await page.setViewportSize({ width: 844, height: 390 })
    await expect.poll(async () => (await menu.boundingBox()).x).toBeGreaterThan(400)
    await menu.getByRole('menuitem', { name: /^Playback speed/ }).tap()
    await menu.getByRole('menuitem', { name: 'Back: Playback speed' }).tap()
    await menu.getByRole('menuitem', { name: 'Close' }).tap()
    await expect(menu).toBeHidden()
    await expect(state(page)).toHaveText('paused')
  } finally {
    await page.close()
  }
})
