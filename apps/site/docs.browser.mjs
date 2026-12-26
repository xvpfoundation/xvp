// Run with the local site, root Playwright dependency and Google Chrome.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import axe from 'axe-core'
import { chromium } from '@playwright/test'
import { latest } from './data/releases.mjs'
import { local } from './origin.mjs'

const origin = local + '/docs/'
const guides = ['web/', 'apple/', 'android/']
const pages = ['', ...guides, 'web/codecs/', 'agents/']

async function open(t, options = {}) {
  const browser = await chromium.launch({ channel: 'chrome' })
  t.after(() => browser.close())
  const page = await browser.newPage({ reducedMotion: 'reduce', ...options })
  page.setDefaultTimeout(7500)
  return page
}

/** Whether a part starts in view, below every bar that stays on the screen. */
const clear = (page, id) =>
  page.evaluate((target) => {
    const part = document.querySelector(`#${target} h2`) ?? document.getElementById(target)
    const bars = [...document.querySelectorAll('.site-header, .contents-fold > summary')]
    const edge = Math.max(...bars.map((bar) => bar.getBoundingClientRect().bottom))
    const { top } = part.getBoundingClientRect()
    return top >= edge - 1 && top < innerHeight - 24
  }, id)

test('the contents list every part, lead to it and mark it', async (t) => {
  const page = await open(t)
  for (const [width, frame] of [
    [390, '.contents-fold'],
    [1280, 'aside'],
  ]) {
    await page.setViewportSize({ width, height: 820 })
    const list = page.locator(frame)
    const summary = list.locator('summary')
    for (const slug of guides) {
      await page.goto(origin + slug)
      const ids = await page
        .locator('.steps > section')
        .evaluateAll((all) => all.map((el) => el.id))
      const links = await list.locator('ul a').all()
      assert.equal(links.length, ids.length)
      for (const [index, link] of links.entries()) {
        if (await summary.count()) await summary.click()
        await link.click()
        await page.waitForURL(origin + slug + '#' + ids[index])
        await link.and(page.locator('[aria-current=location]')).waitFor({ state: 'attached' })
        assert.equal(await list.locator('[aria-current=location]').count(), 1)
        assert.equal(await page.locator('.contents-fold[open]').count(), 0)
        if (await summary.count())
          assert.equal(await summary.locator('.now').textContent(), await link.textContent())
        assert.ok(await clear(page, ids[index]), page.url() + ' ' + width)
      }
    }
  }
})

test('the contents follow the reader, change SDK in place, and close without a choice', async (t) => {
  const page = await open(t)
  // In a low window the contents scroll too. In a high one the last parts never reach the top.
  for (const height of [2100, 480]) {
    await page.setViewportSize({ width: 1280, height })
    await page.goto(origin + 'web/')
    const { parts, turns, hidden } = await page.evaluate(async () => {
      const side = document.querySelector('aside .contents')
      const all = [...document.querySelectorAll('.steps > section')].map((el) => '#' + el.id)
      const order = []
      const missed = []
      for (let y = 0; y < document.documentElement.scrollHeight - innerHeight + 60; y += 60) {
        scrollTo(0, y)
        await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))
        const link = side.querySelector('[aria-current=location]')
        if (order.at(-1) !== link.hash) order.push(link.hash)
        const [row, frame] = [link, side].map((el) => el.getBoundingClientRect())
        if (row.top < frame.top - 1 || row.bottom > frame.bottom + 1) missed.push(link.hash)
      }
      return { parts: all, turns: order, hidden: missed }
    })
    assert.deepEqual(turns, parts)
    assert.deepEqual(hidden, [])
  }
  await page.locator('#tracks').evaluate((el) => el.scrollIntoView())
  await page.locator('aside [href$="/docs/android/#tracks"]').click()
  await page.locator('aside [href="#tracks"][aria-current]').waitFor()
  assert.ok(await clear(page, 'tracks'))

  await page.setViewportSize({ width: 390, height: 760 })
  const summary = page.locator('.contents-fold > summary')
  await summary.click()
  await page.keyboard.press('Escape')
  await page.locator('.contents-fold:not([open]) > summary:focus').waitFor()
  await summary.click()
  await page.mouse.click(4, 4)
  await page.locator('.contents-fold:not([open])').waitFor()
})

/** Runs in a page with everything open, and says what has too little room. */
function crowded() {
  const found = []
  const box = (el) => el.getBoundingClientRect()
  if (document.documentElement.scrollWidth > innerWidth) found.push('the page scrolls sideways')
  for (const pre of document.querySelectorAll('.code pre')) {
    // On a phone a long line scrolls in its own frame. From a tablet on, every line fits.
    const scrolls = innerWidth < 768 && !pre.tabIndex && getComputedStyle(pre).overflowX === 'auto'
    if (pre.scrollWidth > pre.clientWidth + 1 && !scrolls) found.push('cut: ' + pre.ariaLabel)
    const copy = box(pre.parentElement.querySelector('.copy'))
    const lines = document.createRange()
    lines.selectNodeContents(pre)
    const under = [...lines.getClientRects()]
      .filter(({ top, bottom }) => top + bottom > 2 * copy.top && top + bottom < 2 * copy.bottom)
      .some(({ left, right }) => right > copy.left && left < copy.right)
    if (under || copy.right > box(pre).right) found.push('Copy in the way: ' + pre.ariaLabel)
  }
  for (const row of document.querySelectorAll('.facts > div, .pick a')) {
    const { paddingTop, paddingBottom } = getComputedStyle(row)
    const cells = [...row.children].map(box)
    const near = ([a, b]) => b && b.left - a.right < 16 && b.top < a.bottom
    if (cells.some((cell, at) => near([cell, cells[at + 1]])) || parseFloat(paddingTop) < 12)
      found.push('crowded: ' + row.textContent)
    if (paddingTop !== paddingBottom) found.push('uneven: ' + row.textContent)
  }
  for (const link of document.querySelectorAll('.contents a, .contents-fold > summary'))
    if (link.checkVisibility() && link.offsetHeight < 44) found.push('small: ' + link.textContent)
  return found
}

test('samples, rows and links have room at every width, and pass axe in the dark', async (t) => {
  const page = await open(t, { hasTouch: true })
  const issues = []
  page.on('pageerror', (error) => issues.push([page.url(), error.message]))
  // Axe scans the last width of each list.
  for (const [colorScheme, ...widths] of [
    ['dark', 320, 540, 768, 390],
    ['light', 940, 1023, 1024, 1152, 1216, 1366, 1440, 1280],
  ]) {
    await page.emulateMedia({ colorScheme })
    for (const slug of pages) {
      await page.goto(origin + slug)
      await page.evaluate(() =>
        document.querySelectorAll('details').forEach((el) => (el.open = true)),
      )
      for (const width of widths) {
        await page.setViewportSize({ width, height: 820 })
        const found = await page.evaluate(crowded)
        if (found.length) issues.push([slug, width, ...found])
      }
      await page.addScriptTag({ content: axe.source })
      const { violations } = await page.evaluate(() => window.axe.run())
      for (const { id, nodes } of violations) issues.push([slug, id, nodes.map((n) => n.target)])
    }
  }
  assert.deepEqual(issues, [], JSON.stringify(issues, null, 1))
})

test('Copy takes exactly the code, and selects it when there is no clipboard', async (t) => {
  const page = await open(t, { viewport: { width: 375, height: 760 } })
  // Capture the text without writing to the system clipboard.
  await page.addInitScript(() => {
    const writeText = async (text) => (window.copied = text)
    Object.defineProperty(navigator, 'clipboard', { value: { writeText } })
  })
  for (const slug of pages) {
    const install = latest.sdks[slug.slice(0, -1)]?.install.replace(/\s/g, '')
    let installs = false
    await page.goto(origin + slug)
    for (const more of await page.locator('.more:has(.code) > summary').all()) await more.click()
    for (const sample of await page.locator('.code').all()) {
      const code = await sample.locator('code').innerText()
      // A space or a quote that only looks right does not compile.
      assert.match(code, /^[\x20-\x7e\n]+$/)
      await sample.getByRole('button', { name: /^Copy/ }).click()
      await sample.getByRole('button', { name: /^Copied/ }).waitFor()
      assert.equal(await page.evaluate(() => window.copied), code)
      installs ||= code.replace(/\s/g, '') === install
    }
    if (install) assert.ok(installs, slug + ' shows how to install the SDK')
  }
  const button = page.locator('.copy').first()
  await button.getByText(/^Copy$/).waitFor()
  await page.evaluate(
    () => (navigator.clipboard.writeText = () => Promise.reject(new Error('blocked'))),
  )
  await button.click()
  assert.equal(
    await page.evaluate(() => String(getSelection())),
    await page.locator('.code code').first().innerText(),
  )
  assert.doesNotMatch(await button.innerText(), /^Cop(y|ied)$/)
})

test('the whole page copies as Markdown, and opens when there is no clipboard', async (t) => {
  const page = await open(t)
  await page.addInitScript(() => {
    const write = async ([item]) =>
      (window.copied = await (await item.getType('text/plain')).text())
    Object.defineProperty(navigator, 'clipboard', { value: { write } })
  })
  for (const slug of ['web/', 'web/reference/0.1.0/createPlayer/']) {
    await page.goto(origin + slug)
    await page.getByRole('button', { name: 'Copy as Markdown' }).click()
    await page.getByRole('button', { name: 'Copied' }).waitFor()
    const text = await (await fetch(origin + slug + 'index.md')).text()
    assert.equal(await page.evaluate(() => window.copied), text)
    await page.getByRole('button', { name: 'Copy as Markdown' }).waitFor()
  }
  await page.evaluate(
    () => (navigator.clipboard.write = () => Promise.reject(new Error('blocked'))),
  )
  await page.getByRole('button', { name: 'Copy as Markdown' }).click()
  await page.waitForURL('**/index.md')
})

test('older links lead to their part, and each Apple platform to its own', async (t) => {
  const page = await open(t)
  const apple = {
    ios: [/^iPhone and iPad.*iOS 18/, /cargo xtask ios/],
    macos: [/^Mac.*macOS 15/, /script\/build_and_run\.sh/],
    tvos: [/^Apple TV.*tvOS 18/, /cargo xtask tvos/],
  }
  const parts = ['requirements', 'build', 'embed', 'controls', 'troubleshooting']
  for (const width of [390, 1280]) {
    await page.setViewportSize({ width, height: 820 })
    for (const [slug, ids] of [
      ['', ['sdks', 'playback', 'engine']],
      ['web/', parts],
      ['android/', parts],
      ['apple/', [...parts, ...Object.keys(apple).flatMap((id) => [id, 'commands-' + id])]],
    ])
      for (const id of ids) {
        await page.goto(origin + slug + '#' + id)
        await page.waitForFunction(() => scrollY > 0)
        assert.ok(await clear(page, id), slug + id + ' ' + width)
      }
  }
  for (const [id, [version, command]] of Object.entries(apple)) {
    assert.match(await page.locator('#' + id).textContent(), version)
    for (const place of ['#build', '#commands-' + id])
      assert.equal(
        await page
          .locator(place + ' code')
          .filter({ hasText: command })
          .count(),
        1,
      )
  }
})

test('without scripts every sample is readable and the contents still lead on', async (t) => {
  const page = await open(t, { javaScriptEnabled: false, viewport: { width: 320, height: 760 } })
  for (const slug of guides) {
    await page.goto(origin + slug)
    const hidden = page.locator('.code:not(.more .code)').filter({ visible: false })
    assert.equal(await hidden.count(), 0)
    assert.equal(await page.locator('.copy:visible').count(), 0)
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth))
    await page.locator('.contents-fold > summary').click()
    await page.locator('.contents-fold [href="#build"]').click()
    assert.ok(await clear(page, 'build'))
  }
})
