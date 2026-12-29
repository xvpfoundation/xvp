import { expect, prepare, test, toggle } from './browser.mjs'

test('Night Signal opens with named mixes, English subtitles and five chapters', async ({
  page,
}) => {
  await page.goto('/')
  await expect(page.locator('#name')).toHaveText('Night Signal')
  await expect(page.locator('#duration')).toHaveText('1:00')
  await expect(page.locator('#format')).toContainText('1920 × 1080')
  await expect(page.locator('#track-fields')).toBeVisible()
  await expect(page.locator('#audio-track option')).toHaveText([
    'Music and sea · AAC',
    'Sea and signals · AAC',
  ])
  await expect(page.locator('#text-track option')).toHaveText(['Off', 'English', 'العربية'])
  await expect(page.locator('#chapter option')).toHaveCount(6)
  await page.locator('#text-track').selectOption('')
  await page.locator('#reload').click()
  await expect(page.locator('#text-track option:checked')).toHaveText('English')
})

test('a dropped SBV file adds subtitles without replacing the film', async ({ page }) => {
  await page.goto('/')
  await expect(page.locator('#state')).toHaveText('paused')
  await page.evaluate(() => {
    const dataTransfer = new DataTransfer()
    dataTransfer.items.add(new File(['0:00:00.000,0:00:15.000\nDrop one\n'], 'Film.SBV'))
    document.dispatchEvent(new DragEvent('drop', { dataTransfer }))
  })
  await expect(page.locator('[data-xvp-captions]')).toHaveText('Drop one')
  await expect(page.locator('#name')).toHaveText('Night Signal')
  await expect(page.locator('#state')).toHaveText('paused')
  const formats = await page.locator('xvp-player input[type=file]').getAttribute('accept')
  const files = await page.locator('#file').getAttribute('accept')
  expect(files.split(',')).toEqual(expect.arrayContaining(formats.split(',')))
})

test('Arabic subtitles clear the phone controls and follow chapter and audio changes', async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 850 })
  await page.goto('/')
  await page.locator('#start').click()
  const cue = page.locator('[data-xvp-captions] span')
  await expect(cue).toContainText('Mum whistled three notes')
  await toggle(page)
  await expect(page.locator('#state')).toHaveText('paused')
  await page.locator('#text-track').selectOption({ label: 'العربية' })
  await expect(cue).toContainText('كانت أمي')
  await expect(cue).toHaveCSS('direction', 'rtl')
  const box = await cue.boundingBox()
  expect(box.y + box.height).toBeLessThan((await page.locator('#seek').boundingBox()).y)
  const audio = page.locator('#audio-track')
  await audio.selectOption({ label: 'Sea and signals · AAC' })
  await expect(audio).toHaveAttribute('aria-busy', 'false')
  await expect(audio.locator('option:checked')).toHaveText('Sea and signals · AAC')
  await page.locator('#chapter').selectOption('36')
  await expect(page.locator('#current')).toHaveText('0:36')
  await expect(cue).toContainText('كان هناك')
  await page.locator('#text-track').selectOption('')
  await expect(cue).toHaveCount(0)
})

test('the controls fit a thumb in every window, also in fullscreen', async ({ browser }) => {
  const page = await browser.newPage({ hasTouch: true, reducedMotion: 'reduce' })
  await prepare(page)
  try {
    await page.goto('/')
    await expect(page.locator('#state')).toHaveText('paused')
    await page.locator('#start').tap()
    await expect(page.locator('#state')).toHaveText('playing')
    await page.locator('#play').tap()
    await expect(page.locator('#state')).toHaveText('paused')
    for (const [width, height] of [
      [320, 568],
      [360, 640],
      [430, 932],
      [640, 360],
      [844, 390],
      [1024, 500],
      [1440, 720],
    ]) {
      const size = width + ' × ' + height
      await page.setViewportSize({ width, height })
      await page.evaluate(() => scrollTo(0, 0))
      const [layout, content] = await page.evaluate(() => [
        document.documentElement.offsetWidth,
        document.documentElement.scrollWidth,
      ])
      expect(content, size).toBe(layout)
      const stage = await page.locator('#stage').boundingBox()
      expect(stage.y + stage.height, size).toBeLessThanOrEqual(height)
      expect(Math.abs(stage.x + stage.width / 2 - width / 2), size).toBeLessThan(1)
      const boxes = []
      // A narrow player gives up buttons that the menu has too, but never these.
      const always = ['play', 'settings', 'full', 'seek']
      for (const id of [...always, 'back-ten', 'forward-ten', 'mute', 'cc', 'pip']) {
        const box = await page.locator('#' + id).boundingBox()
        const which = id + ' at ' + size
        if (!box) {
          expect(always, which).not.toContain(id)
          continue
        }
        // Firefox counts in fractions of a pixel.
        expect(box.width, which).toBeGreaterThan(43.9)
        // The line itself is thin. A thumb can also press right above and below it.
        expect(box.height, which).toBeGreaterThan(id === 'seek' ? 31.9 : 43.9)
        expect(box.x, which).toBeGreaterThanOrEqual(stage.x)
        expect(box.x + box.width, which).toBeLessThanOrEqual(stage.x + stage.width)
        expect(box.y, which).toBeGreaterThanOrEqual(stage.y)
        expect(box.y + box.height, which).toBeLessThanOrEqual(stage.y + stage.height + 1)
        for (const [other, { x, y, width: wide, height: high }] of boxes) {
          const apart =
            box.x >= x + wide - 1 ||
            x >= box.x + box.width - 1 ||
            box.y >= y + high - 1 ||
            y >= box.y + box.height - 1
          expect(apart, which + ' covers ' + other).toBe(true)
        }
        boxes.push([id, box])
      }
    }
    await page.locator('#full').tap()
    await expect(page.locator('#stage:fullscreen')).toBeVisible()
    await expect(page.getByRole('button', { name: 'Exit fullscreen' })).toBeVisible()
    await page.locator('#full').tap()
    await expect(page.locator('#stage:fullscreen')).toHaveCount(0)
  } finally {
    await page.close()
  }
})

test('switching mixes preserves subtitle options and keyboard selection', async ({
  page,
  browserName,
}) => {
  await page.goto('/')
  await expect(page.locator('#state')).toHaveText('paused')
  const subtitles = page.locator('#text-track')
  const english = await subtitles.locator('option:checked').elementHandle()
  const audio = page.locator('#audio-track')
  await audio.selectOption({ index: 1 })
  await expect(audio).toHaveAttribute('aria-busy', 'false')
  await expect(page.locator('#state')).toHaveText('paused')
  expect(await english.evaluate((option) => option.isConnected)).toBe(true)
  // The macOS popup is outside Playwright's keyboard target in Firefox
  // and WebKit. Exercise keyboard selection on the closed control there.
  if (browserName === 'firefox') await subtitles.press('End')
  else if (browserName === 'webkit') await subtitles.selectOption({ label: 'العربية' })
  else {
    await subtitles.press('Space')
    await page.keyboard.press('ArrowDown')
    await page.keyboard.press('Enter')
  }
  await expect(subtitles.locator('option:checked')).toHaveText('العربية')
  if (browserName === 'webkit') {
    await subtitles.press('e')
    await expect(subtitles.locator('option:checked')).toHaveText('English')
  }
  await expect(subtitles).toBeFocused()
  await expect(page.locator('#state')).toHaveText('paused')
})

test('opening settings keeps a choice focused before the toggle event', async ({ page }) => {
  await page.goto('/')
  await expect(page.locator('#duration')).toHaveText('1:00')
  const kept = await page.locator('#settings').evaluate((settings) => {
    const menu = window.part('#menu')
    return new Promise((resolve) => {
      settings.click()
      const choice = [...menu.querySelectorAll('button')].find((item) =>
        item.textContent.startsWith('Subtitles'),
      )
      choice.focus()
      menu.addEventListener('toggle', () => resolve(choice.matches(':focus')), { once: true })
    })
  })
  expect(kept).toBe(true)
})

test('caption announcements preserve keyboard focus and follow the selected language', async ({
  page,
}) => {
  await page.setViewportSize({ width: 320, height: 680 })
  await page.goto('/')
  await page.locator('#start').click()
  const cue = page.locator('[data-xvp-captions] span')
  await expect(cue).toContainText('Mum whistled')
  await toggle(page)
  const aloud = page.getByRole('menuitemcheckbox', { name: 'Read by screen readers' })
  const open = async () => {
    await page.locator('#settings').press('Enter')
    await page.getByRole('menuitem', { name: /^Subtitles/ }).press('Enter')
    await expect(aloud).toBeVisible()
  }
  await open()
  await expect(aloud).not.toBeChecked()
  await aloud.focus()
  await page.keyboard.press('Space')
  await expect(aloud).toBeChecked()
  await expect(aloud).toBeFocused()
  const phrase = page.locator('[data-xvp-announcements] > div')
  await expect(phrase).toContainText('Mum whistled')
  await expect(phrase).toHaveAttribute('lang', 'en')
  await page.keyboard.press('Escape')
  await page.locator('#text-track').selectOption({ label: 'العربية' })
  await expect(phrase).toContainText('كانت أمي')
  await expect(phrase).toHaveAttribute('lang', 'ar')
  await expect(phrase).toHaveCSS('direction', 'rtl')
  await expect(cue).toHaveAttribute('aria-hidden', 'true')
  await open()
  expect(
    await aloud.evaluate((b) => b.scrollWidth <= b.clientWidth && b.scrollHeight <= b.clientHeight),
  ).toBe(true)
  await aloud.focus()
  await page.keyboard.press('Enter')
  await expect(aloud).toBeFocused()
  await expect(aloud).not.toBeChecked()
  await expect(phrase).toHaveCount(0)
  await expect(cue).not.toHaveAttribute('aria-hidden', 'true')
  await expect(cue).toHaveAttribute('lang', 'ar')
})
