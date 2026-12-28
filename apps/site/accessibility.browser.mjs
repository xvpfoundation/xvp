// Run from apps/site with a built site on the local Worker. Scans are local only.
import { describe, test } from 'node:test'
import assert from 'node:assert/strict'
import { readdirSync, readFileSync, statSync } from 'node:fs'
import { chromium, webkit } from '@playwright/test'
import { local } from './origin.mjs'
import { doubled } from './rings.mjs'
import axe from 'axe-core'

const origin = local + '/'
// The folder of the build, as for build.mjs.
const dist = process.env.SITE_OUT ?? 'dist'
const files = readdirSync(dist, { recursive: true }).filter((path) => path.endsWith('.html'))
const address = (file) =>
  file.replace('index.html', '').replace('404.html', 'missing-page/').replace('500.html', '500/')
// The pages of the reference are alike. The first and the longest of each SDK stand for the rest.
const reference = files.filter((file) => /\/reference\/.+\/.+\//.test('/' + file))
const bytes = (file) => statSync(dist + '/' + file).size
const alike = new Set(
  Object.values(Object.groupBy(reference, (file) => file.split('/')[1])).flatMap((list) =>
    list.toSorted((a, b) => bytes(b) - bytes(a)).slice(1),
  ),
)
const pages = files.filter((file) => !alike.has(file)).map(address)

const safari = Boolean(process.env.WEBKIT)
// macOS WebKit uses Option+Tab to include links with default keyboard settings.
const tab = safari && process.platform === 'darwin' ? 'Alt+Tab' : 'Tab'

const touch = {
  isMobile: true,
  hasTouch: true,
  viewport: { width: 320, height: 740 },
  reducedMotion: 'reduce',
}
const desktop = { viewport: { width: 1280, height: 850 }, reducedMotion: 'reduce' }

const launch = () => (safari ? webkit.launch() : chromium.launch({ channel: 'chrome' }))

/** With `cutout`, a style can give the page the safe area of a phone: --inset-top and so on. */
async function newPage(browser, { cutout, ...options }) {
  const page = await browser.newPage(options)
  page.setDefaultTimeout(7500)
  if (cutout) {
    // Such a phone is an iPhone, where a page element has no fullscreen.
    await page.addInitScript(() =>
      Object.defineProperty(Document.prototype, 'fullscreenEnabled', { get: () => false }),
    )
    // The styles of the player are in its script.
    await page.route(/(\/|\.css|\/player\.js)(\?|$)/, async (route) => {
      const response = await route.fetch()
      const body = (await response.text()).replace(
        /env\(safe-area-inset-(\w+)[^)]*\)/g,
        'var(--inset-$1, 0px)',
      )
      const contentType = response.headers()['content-type']
      await route.fulfill({ status: response.status(), contentType, body })
    })
  }
  return page
}

async function open(t, options, path) {
  const browser = await launch()
  t.after(() => browser.close())
  const page = await newPage(browser, options)
  await page.goto(origin + path)
  return page
}

/** Runs a check on every page, three at a time. The check returns what is wrong, in words. */
async function everyPage(options, check, paths = pages) {
  const queue = [...paths]
  const issues = []
  while (queue.length) {
    const browser = await launch()
    // Chrome without a window quits after half a minute when an update waits for it.
    const late = Date.now() + 12_000
    const work = async () => {
      const page = await newPage(browser, options)
      page.on('pageerror', (error) => issues.push(`${page.url()} ${error.message}`))
      while (queue.length && Date.now() < late) {
        const path = queue.shift()
        await page.goto(origin + path)
        for (const issue of await check(page, path)) issues.push(`/${path} ${issue}`)
      }
    }
    try {
      await Promise.all([work(), work(), work()])
    } finally {
      await browser.close()
    }
  }
  assert.deepEqual(issues, [])
}

/** Play the sample and pause it, so that all controls of the player stay. They are in its shadow
 * root, which locators reach too. */
async function begin(page) {
  await page.locator('#start').tap()
  await page.waitForFunction(() => document.querySelector('xvp-player').currentTime > 0)
  await page.locator('#play').tap()
  await page.waitForFunction(() => document.querySelector('xvp-player').state === 'paused')
}

/** The text size of the browser, which moves the breakpoints too. Only Chrome lets a test set it. */
async function enlarge(page, scale) {
  if (safari) return
  page.settings ??= await page.context().newCDPSession(page)
  await page.settings.send('Page.setFontSizes', {
    fontSizes: { standard: 16 * scale, fixed: 13 * scale },
  })
}

/** What axe finds, with the size of touch targets. Words that open the glossary count as text. */
async function findings(page) {
  await page.addScriptTag({ content: axe.source })
  return page.evaluate(async () => {
    // Sample the final foreground and background colors, after styles finish applying.
    await document.fonts.ready
    await Promise.all(document.getAnimations().map(({ finished }) => finished.catch(() => {})))
    window.axe.configure({
      rules: [{ id: 'target-size', selector: ':not(.term-link, select > button)' }],
    })
    const { violations } = await window.axe.run({
      resultTypes: ['violations'],
      rules: { 'target-size': { enabled: true } },
    })
    return violations.map(
      ({ id, nodes }) =>
        `${id} at ${nodes.map(({ target }) => target).join(', ')}. ${nodes[0].failureSummary}`,
    )
  })
}

describe('accessibility', { concurrency: 3 }, () => {
  for (const [layout, options] of Object.entries({
    mobile: touch,
    tablet: { ...touch, viewport: { width: 820, height: 1180 }, colorScheme: 'dark' },
    desktop,
    'dark desktop': { ...desktop, colorScheme: 'dark' },
  })) {
    test('all pages expose landmarks and pass axe in ' + layout + ' layout', () =>
      everyPage(options, async (page) => {
        const issues = await page.evaluate(() => {
          // What is behind a "see more" counts too. The contents of a page would cover it.
          for (const more of document.querySelectorAll(
            'main details:not(.index-small, .contents-fold)',
          ))
            more.open = true
          const ids = [...document.querySelectorAll('[id]')].map(({ id }) => id)
          return ids.filter((id, at) => ids.indexOf(id) !== at).map((id) => 'two of #' + id)
        })
        if ((await page.getByRole('main').count()) !== 1) issues.push('needs one main')
        if ((await page.getByRole('heading', { level: 1 }).count()) !== 1)
          issues.push('needs one h1')
        return [...issues, ...(await findings(page))]
      }),
    )
  }

  test('reflow with enlarged type, text spacing, rotation and breakpoint changes', () =>
    everyPage(touch, async (page, path) => {
      const issues = []
      if (!path) await begin(page)
      for (const [width, height, size = 100] of [
        [320, 740],
        [390, 844],
        [667, 320],
        [767, 390],
        [768, 390],
        [959, 700],
        [960, 700],
        [1023, 700],
        [1024, 700],
        ...(safari ? [] : [320, 390, 810, 1280].map((wide) => [wide, 800, 200])),
        [320, 740, 'spacing'],
      ]) {
        await page.setViewportSize({ width, height })
        await enlarge(page, size === 200 ? 2 : 1)
        if (size === 'spacing')
          await page.addStyleTag({
            content:
              '*:not(svg){letter-spacing:.12em!important;word-spacing:.16em!important;line-height:1.5!important}p{margin-bottom:2em!important}',
          })
        const errors = await page.evaluate(async (screen) => {
          await new Promise(requestAnimationFrame)
          const wrong = []
          // Compare with the real screen. Chrome's phone mode widens innerWidth to fit an overflow.
          const { scrollWidth } = document.documentElement
          if (scrollWidth > screen) wrong.push(`is ${scrollWidth} wide`)
          const cut = (el) => {
            const box = el.getBoundingClientRect()
            for (let up = el.parentElement; up; up = up.parentElement) {
              const { overflowX } = getComputedStyle(up)
              if (overflowX === 'auto' || overflowX === 'scroll') return false
              const edge = up.getBoundingClientRect()
              if (
                overflowX !== 'visible' &&
                (box.left < edge.left - 1 || box.right > edge.right + 1)
              )
                return true
            }
          }
          const { shadowRoot } = document.querySelector('xvp-player') ?? {}
          const timeline = shadowRoot?.querySelector('#timeline').getBoundingClientRect()
          for (const el of [
            ...document.querySelectorAll(
              '.site-header :is(a, button, svg), .button, .copy, .note-mark, summary, .segments, .segments > *, .sdk-switch a, .filters, .file-tools',
            ),
            ...(shadowRoot?.querySelectorAll('#controls button') ?? []),
          ]) {
            const box = el.getBoundingClientRect()
            if (!box.width || !el.checkVisibility() || el.matches('.visually-hidden')) continue
            const name = (el.ariaLabel ?? el.textContent.trim().slice(0, 24)) || el.localName
            if (cut(el)) wrong.push(`cuts off “${name}”`)
            if (
              !el.matches('svg, summary, .note-mark') &&
              (el.scrollWidth > el.clientWidth + 2 || el.scrollHeight > el.clientHeight + 2)
            )
              wrong.push(
                `“${name}” needs ${el.scrollWidth} by ${el.scrollHeight}, has ${el.clientWidth} by ${el.clientHeight}`,
              )
            if (el.closest('.site-header')) {
              const over = document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2)
              if (!el.contains(over) && !over?.contains(el))
                wrong.push(`something covers “${name}”`)
              if (box.width < 20) wrong.push(`“${name}” is ${Math.round(box.width)} wide`)
            }
            if (el.getRootNode() !== shadowRoot) continue
            if (box.width < 24 || box.height < 24) wrong.push(`“${name}” is too small`)
            if (box.bottom > timeline.top + 1) wrong.push(`the timeline overlaps “${name}”`)
          }
          return [...new Set(wrong)]
        }, width)
        issues.push(...errors.map((error) => `at ${width}, ${size}: ${error}`))
      }
      return issues
    }))

  test('skip link, two-way tab order, menu dismissal, touch targets and landscape scrolling', async (t) => {
    const page = await open(t, touch, 'platforms/')
    const focused = page.locator(':focus')
    await page.keyboard.press(tab)
    await page.keyboard.press('Enter')
    await page.locator('#main:focus').waitFor()
    await page.goto(origin + 'docs/apple/')
    const toggle = page.getByRole('button', { name: 'Menu' })
    const menu = page.locator('#site-menu')
    await toggle.press('Enter')
    await menu.waitFor()
    await page.keyboard.press(tab)
    // The logo is the link home, so the menu starts at the first section.
    assert.equal(await focused.getAttribute('href'), '/platforms/')
    await page.keyboard.press('Shift+' + tab)
    assert.equal(await focused.getAttribute('aria-label'), 'Menu')
    await page.keyboard.press(tab)
    await page.keyboard.press('Escape')
    await menu.waitFor({ state: 'hidden' })
    assert.equal(await focused.getAttribute('aria-label'), 'Menu')
    await page.setViewportSize({ width: 667, height: 320 })
    await toggle.tap()
    await menu.waitFor()
    assert.deepEqual(await findings(page), [])
    const links = menu.getByRole('link')
    assert.ok(
      await links.evaluateAll((nodes) =>
        nodes.every((el) => el.getBoundingClientRect().height >= 44),
      ),
    )
    await links.last().tap()
    await page.waitForURL(origin + 'about/')
  })

  test('the menu does not stay open over the page when the focus leaves it', async (t) => {
    const page = await open(t, touch, 'platforms/')
    const menu = page.locator('#site-menu')
    await page.getByRole('button', { name: 'Menu' }).press('Enter')
    await menu.getByRole('link').last().press(tab)
    await menu.waitFor({ state: 'hidden' })
  })

  for (const [path, fold] of [
    ['docs/web/', '.contents-fold'],
    ['articles/how-video-works/', '.mobile-index details'],
  ])
    test('the contents of /' + path + ' lead to a section and make room for it', async (t) => {
      const page = await open(t, touch, path)
      for (const [width, height, scale] of [
        [320, 740, 1],
        [667, 320, 1],
        ...(safari
          ? []
          : [
              [320, 568, 2],
              [667, 320, 2],
            ]),
      ]) {
        await page.setViewportSize({ width, height })
        await enlarge(page, scale)
        await page.goto(origin + path)
        const link = page.locator(fold + ' a[href^="#"]').nth(5)
        const section = page.locator(await link.getAttribute('href'))
        await page.locator(fold + ' summary').tap()
        await link.tap()
        await section.and(page.locator(':focus, :has(h2:focus)')).waitFor()
        assert.equal(await page.locator(fold + '[open]').count(), 0)
        const seen = await section.locator('h2').evaluate((el) => {
          const { left, top } = el.getBoundingClientRect()
          const line = parseFloat(getComputedStyle(el).lineHeight)
          return [2, line - 2].every((y) =>
            el.contains(document.elementFromPoint(left + 4, top + y)),
          )
        })
        assert.ok(
          seen,
          `no room for the heading in ${width} by ${height} at ${scale} times the size`,
        )
      }
    })

  test('SVG references resolve and draw their artwork', async () => {
    const drawings = files
      .filter((file) => readFileSync(dist + '/' + file, 'utf8').includes('<use '))
      .map(address)
    for (const options of [desktop, touch])
      await everyPage(
        options,
        (page) =>
          page.evaluate(() => {
            const issues = []
            for (const details of document.querySelectorAll('main details')) details.open = true
            for (const use of document.querySelectorAll('svg use')) {
              const href = use.getAttribute('href')
              if (!(document.getElementById(href.slice(1)) instanceof SVGElement))
                issues.push(`has no artwork for ${href}`)
              // A symbol has bounds only where the page places a copy of it.
              if (use.closest('defs') || !use.ownerSVGElement.checkVisibility()) continue
              const { width, height } = use.getBoundingClientRect()
              if (!width || !height) issues.push(`${href} draws at ${width} by ${height}`)
            }
            return issues
          }),
        drawings,
      )
  })

  test('linked sections start below the header and the bars under it', async () => {
    // Fragment links navigate to a section. SVG references above only draw artwork.
    const fragment = /<(?:a|area|link)\s[^>]*?\bhref="([^"]*#[^"]+)"/gi
    const links = files.flatMap((file) =>
      [...readFileSync(dist + '/' + file, 'utf8').matchAll(fragment)]
        .map(([, link]) => new URL(link, origin + address(file)))
        .filter(({ href }) => href.startsWith(origin)),
    )
    const targets = Map.groupBy(links, ({ pathname }) => pathname.slice(1))
    for (const options of [desktop, { ...touch, viewport: { width: 390, height: 800 } }])
      await everyPage(
        options,
        (page, path) =>
          page.evaluate(
            async (hashes) => {
              const issues = []
              for (const hash of hashes) {
                const target = document.getElementById(hash.slice(1))
                if (!target) {
                  issues.push(`has no ${hash}`)
                  continue
                }
                await new Promise((done) => {
                  addEventListener('hashchange', done, { once: true })
                  location.hash = hash
                })
                const { top } = document.querySelector('.site-header').getBoundingClientRect()
                if (top) issues.push(`${hash} moves the header to ${top}`)
                const titles = 'h1, h2, h3, h4, summary, th, dt, strong'
                const title =
                  [target, ...target.querySelectorAll('*')].find(
                    (el) => el.matches(titles) && el.checkVisibility(),
                  ) ?? target
                const box = title.getBoundingClientRect()
                const over = document.elementFromPoint(box.x + 4, box.y + 2)
                if (!over || !(target.contains(over) || over.contains(target)))
                  issues.push(`${hash} is under ${over?.className ?? 'the edge'}, at ${box.y}`)
              }
              return issues
            },
            [...new Set(targets.get(path)?.map(({ hash }) => hash))],
          ),
        [...targets.keys()],
      )
  })

  test('landscape player links show the entire player below the header', async (t) => {
    for (const [width, height] of [
      [667, 320],
      [844, 390],
    ]) {
      const page = await open(t, { ...touch, viewport: { width, height } }, '#player')
      await page.locator('#player:target').waitFor()
      const header = await page.locator('.site-header').boundingBox()
      const player = await page.locator('xvp-player').boundingBox()
      assert.ok(player.y >= header.height - 1)
      assert.ok(player.y + player.height <= height)
    }
  })

  test('fine print opens beside its mark, stays on screen and needs no scripts', async () => {
    for (const javaScriptEnabled of [true, false])
      await everyPage({ ...touch, javaScriptEnabled }, async (page) => {
        const issues = []
        for (const mark of await page.locator('.note-mark:visible').all()) {
          const name = await mark.getAttribute('aria-label')
          const card = page.locator('#' + (await mark.getAttribute('popovertarget')))
          if (await card.isVisible()) issues.push(`“${name}” is open`)
          await mark.tap({ timeout: 1000 }).catch(() => {})
          if (!(await card.isVisible())) {
            issues.push(`“${name}” cannot be opened`)
            continue
          }
          const box = await card.boundingBox()
          const beside = await mark.boundingBox()
          if (!(box.x > 0 && box.x + box.width < 320 && box.y > 0 && box.y + box.height < 740))
            issues.push(`“${name}” touches the edge, from ${box.x} to ${box.x + box.width}`)
          const above = Math.abs(box.y + box.height - beside.y)
          if (Math.min(above, Math.abs(box.y - beside.y - beside.height)) > 12)
            issues.push(`“${name}” opens away from its mark`)
          await page.keyboard.press('Escape')
          await card.waitFor({ state: 'hidden' })
        }
        return issues
      })
  })

  test('without scripts the menu opens, pages keep their width and no control is dead', async (t) => {
    const options = { ...touch, javaScriptEnabled: false }
    const page = await open(t, options, 'platforms/')
    await page.getByRole('button', { name: 'Menu' }).tap()
    await page.locator('#site-menu').getByRole('link', { name: 'Docs' }).tap()
    await page.waitForURL(origin + 'docs/')
    await everyPage(options, (other) =>
      other.evaluate(() => {
        const dead = [...document.querySelectorAll('button, input, select, [role=tab]')].filter(
          (el) =>
            !el.disabled && !el.popoverTargetElement && el.checkVisibility() && el.offsetWidth,
        )
        const issues = dead.map(
          (el) => `has a dead ${el.id || el.ariaLabel || el.textContent.trim()}`,
        )
        if (document.documentElement.scrollWidth > 320) issues.push('is too wide')
        return issues
      }),
    )
  })

  test('the player’s menu, an article walkthrough and the glossary stay in reach on a phone', async (t) => {
    const page = await open(t, touch, '')
    const errors = []
    page.on('pageerror', (error) => errors.push(error.message))
    const sheet = () =>
      page.waitForFunction(() => {
        const { shadowRoot } = document.querySelector('xvp-player')
        const box = shadowRoot.querySelector('#menu .panel').getBoundingClientRect()
        const within = box.left >= 0 && box.right <= innerWidth && box.bottom <= innerHeight
        return within && box.top > 0 && box.width > 0
      })
    await begin(page)
    await page.locator('#settings').tap()
    await sheet()
    assert.deepEqual(await findings(page), [])
    for (const name of ['Quality', 'Playback speed', 'Sound', 'Subtitles', 'Chapters', 'More']) {
      await page.getByRole('menuitem', { name }).tap()
      await sheet()
      assert.deepEqual(await findings(page), [], name)
      await page.getByRole('menuitem', { name: /^Back:/ }).tap()
    }
    // A press beside the sheet closes it, and does nothing else.
    await page.touchscreen.tap(160, 40)
    await page.locator('#menu').waitFor({ state: 'hidden' })
    assert.equal(page.url(), origin)
    await page.goto(origin + 'articles/how-video-works/#frame-tour')
    await page.locator('#frame-tour [data-still="721"][src]').first().waitFor()
    await page.locator('#ft-begin').tap()
    await page.locator('#ft-next').tap()
    await page.locator('#frame-tour[data-step="1"]').waitFor()
    await page.locator('.mobile-index summary').tap()
    await page.locator('.mobile-index a[href="#glossary"]').tap()
    await page.waitForURL(origin + 'articles/how-video-works/#glossary')
    await page.locator('#glossary h2:focus').waitFor()
    assert.deepEqual(errors, [])
  })

  test('phone cutouts leave navigation, video controls and text accessible', () =>
    everyPage({ ...touch, cutout: true }, async (page, path) => {
      const issues = []
      const viewport = await page.locator('meta[name="viewport"]').getAttribute('content')
      if (!viewport.includes('viewport-fit=cover')) issues.push('does not reach the edges')
      const phones = [
        [390, 844, 59, 0, 34],
        [844, 390, 0, 59, 21],
      ]
      if (!path) {
        phones.push([412, 915, 32, 0, 24], [915, 412, 0, 40, 24], [667, 320, 0, 44, 21])
        await begin(page)
      }
      const look = async (width, height, top, side, bottom) => {
        await page.setViewportSize({ width, height })
        const found = await page.evaluate(
          async ([wide, high, ...insets]) => {
            const [above, beside, below] = insets
            for (const [name, value] of Object.entries({
              top: above,
              bottom: below,
              left: beside,
              right: beside,
            }))
              document.documentElement.style.setProperty('--inset-' + name, value + 'px')
            document.querySelector('#player')?.scrollIntoView({ behavior: 'instant' })
            await new Promise(requestAnimationFrame)
            const { shadowRoot } = document.querySelector('xvp-player') ?? {}
            const wrong = []
            const texts = '.site-header :is(a, button), main :is(h1, h2, p, summary, .button)'
            const filled = shadowRoot?.querySelector('#stage.filled')
            for (const el of [
              // The filled player covers the page.
              ...(filled ? [] : document.querySelectorAll(texts)),
              ...(shadowRoot?.querySelectorAll('#controls button, #timeline') ?? []),
            ]) {
              const box = el.getBoundingClientRect()
              if (
                !box.width ||
                !el.checkVisibility() ||
                el.closest('.visually-hidden, .table-frame')
              )
                continue
              const fixed = el.closest('.site-header') || el.getRootNode() === shadowRoot
              if (
                box.left < beside - 1 ||
                box.right > wide - beside + 1 ||
                (fixed && (box.top < above - 1 || box.bottom > high - below + 1))
              )
                wrong.push(
                  `${wide}: “${el.ariaLabel || el.id || el.textContent.trim().slice(0, 24)}” is in the cutout`,
                )
            }
            if (document.documentElement.scrollWidth > wide) wrong.push(`${wide}: is too wide`)
            return wrong
          },
          [width, height, top, side, bottom],
        )
        issues.push(...found)
      }
      for (const phone of phones) await look(...phone)
      if (path) return issues
      // Away from the edges the player needs no room for a cutout.
      const inset = () =>
        page.locator('xvp-player').evaluate((node) => {
          const player = node.shadowRoot.querySelector('#stage').getBoundingClientRect()
          const timeline = node.shadowRoot.querySelector('#timeline').getBoundingClientRect()
          return timeline.left - player.left
        })
      if ((await inset()) > 20) issues.push('the timeline is short beside a cutout')
      // The filled screen of a phone reaches all of them.
      await page.locator('#full').tap()
      await page.locator('#stage.filled').waitFor()
      for (const phone of phones) {
        const [width, height] = phone
        await page.setViewportSize({ width, height })
        // It follows when the phone turns.
        await page.waitForFunction(
          ([wide, high]) => {
            const { shadowRoot } = document.querySelector('xvp-player')
            const box = shadowRoot.querySelector('#stage').getBoundingClientRect()
            return box.width === wide && box.height === high
          },
          [width, height],
        )
        await look(...phone)
      }
      if ((await inset()) < 44) issues.push('the filled player does not mind the cutout')
      return issues
    }))

  test('the player keeps its choices and its menu in reach when a phone turns', async (t) => {
    const page = await open(t, touch, '')
    await begin(page)
    const menu = page.locator('#menu')
    const settings = page.locator('#settings')
    const action = (name) => menu.getByRole('menuitem', { name })
    const choose = async (name) => {
      await menu.getByRole('menuitemradio', { name, exact: true }).tap()
      await menu.waitFor({ state: 'hidden' })
    }
    await settings.tap()
    await action(/^Sound/).tap()
    await choose('English narration')
    await settings.tap()
    assert.equal(
      await action(/^Sound/)
        .locator('small')
        .textContent(),
      'English narration',
    )
    await action(/^Subtitles/).tap()
    const size = menu.locator('output').first()
    assert.equal(await size.textContent(), '100%')
    await action(/^Size \+/).tap()
    await action(/^Size \+/).tap()
    assert.equal(await size.textContent(), '150%')
    // On its side a phone has more room beside the picture than below it.
    await page.setViewportSize({ width: 667, height: 320 })
    await page.locator('#menu.side').waitFor()
    const panel = await menu.locator('.panel').boundingBox()
    assert.ok(panel.y === 0 && panel.height === 320 && panel.x > 200)
    assert.equal(panel.x + panel.width, 667)
    await choose('العربية')
    await settings.tap()
    await action(/^Subtitles/).tap()
    assert.equal(await menu.getByRole('menuitemradio', { name: 'العربية' }).isChecked(), true)
    assert.equal(await size.textContent(), '150%')
    const list = menu.locator('.rows')
    await list.evaluate((node) => (node.scrollTop = node.scrollHeight))
    const offset = await list.evaluate((node) => node.scrollTop)
    assert.ok(offset > 0)
    const aloud = menu.getByRole('menuitemcheckbox', { name: 'Read by screen readers' })
    await aloud.tap()
    assert.equal(await aloud.isChecked(), true)
    assert.ok(Math.abs((await list.evaluate((node) => node.scrollTop)) - offset) <= 1)
    await action(/^Back:/).tap()
    await action(/^Close/).tap()
    await menu.waitFor({ state: 'hidden' })
  })

  test('short phones show the whole player with its controls at once', async (t) => {
    const page = await open(t, touch, '')
    await begin(page)
    for (const [width, height] of [
      [320, 568],
      [390, 640],
      [430, 664],
    ]) {
      await page.setViewportSize({ width, height })
      await page.evaluate(() => scrollTo({ top: 0, behavior: 'instant' }))
      const player = await page.locator('xvp-player').boundingBox()
      assert.equal(player.width, width)
      assert.ok(player.y + player.height <= height, String(width))
      // The line at the bottom of a phone without a home button.
      for (const button of await page.locator('#controls button:visible, #timeline').all()) {
        const box = await button.boundingBox()
        assert.ok(box.y + box.height <= height - 21, String(width))
      }
    }
  })

  test('on a phone the feature filter stands over its columns and a row opens its limits', async (t) => {
    const page = await open(
      t,
      { ...touch, viewport: { width: 390, height: 844 } },
      'platforms/features/',
    )
    const row = page.locator('.matrix tr:has(details)').first()
    const columns = await page.evaluate(() =>
      [...document.querySelectorAll('.platforms label')].slice(1).map((label, at) => {
        const middle = (el) => el.getBoundingClientRect().x + el.offsetWidth / 2
        const mark = document.querySelectorAll('.matrix tbody tr:first-child .state')[at]
        return [label.getBoundingClientRect().y, Math.abs(middle(label) - middle(mark))]
      }),
    )
    assert.equal(columns.length, 5)
    assert.ok(
      columns.every(([y, apart]) => y === columns[0][0] && apart < 8),
      String(columns),
    )
    assert.ok((await row.boundingBox()).height >= 44)
    await row.locator('td').last().tap()
    const limits = row.locator('dl')
    await limits.waitFor()
    const box = await limits.boundingBox()
    assert.ok(box.x >= 0 && box.x + box.width <= 390)
    await page.getByRole('radio', { name: 'Android' }).check()
    await limits.waitFor({ state: 'hidden' })
    assert.ok(await row.locator('.why').isVisible())
  })

  test('glossary definitions avoid the header and the cutouts', async (t) => {
    const page = await open(t, { ...touch, cutout: true }, 'articles/how-video-works/')
    await page.addStyleTag({
      content:
        'html { --inset-bottom: 21px } @media (orientation: landscape) { html { --inset-left: 44px; --inset-right: 44px } }',
    })
    for (const [width, height] of [
      [390, 844],
      [667, 320],
    ]) {
      await page.setViewportSize({ width, height })
      const link = page.locator('.term-link:visible').first()
      await link.evaluate((el) => scrollBy(0, el.getBoundingClientRect().top - innerHeight * 0.65))
      await link.tap()
      const box = await page.locator('#term-card').boundingBox()
      const header = await page.locator('.site-header').boundingBox()
      const side = width > height ? 44 : 0
      assert.ok(box.x >= side && box.x + box.width <= width - side + 1)
      assert.ok(box.y >= header.height && box.y + box.height <= height - 21)
      if (width > height) assert.ok(box.height > 145)
      await page.keyboard.press('Escape')
    }
  })

  test('keyboard focus stays on the screen with a ring that nothing covers', async () => {
    for (const viewport of [touch.viewport, { width: 844, height: 390 }])
      await everyPage({ ...touch, viewport }, async (page) => {
        await page.keyboard.press(tab)
        return page.evaluate(async (waits) => {
          const issues = new Set()
          const stops = [
            ...document.querySelectorAll('a[href], button, input, select, summary, [tabindex="0"]'),
          ].filter(
            (el) => el.tabIndex >= 0 && !el.disabled && el.checkVisibility() && el.offsetWidth,
          )
          for (const el of [...stops, ...stops.toReversed()]) {
            el.focus()
            // WebKit scrolls to the focus with the next frame.
            if (waits) await new Promise(requestAnimationFrame)
            const name = el.ariaLabel ?? (el.textContent.trim().slice(0, 24) || el.id)
            const rings = [[el], [el.closest('label, .code')], [el.closest('#timeline'), '::after']]
              .filter(([node]) => node)
              .map((where) => getComputedStyle(...where))
            const ring = rings.find(({ outlineStyle }) => outlineStyle !== 'none')
            if (!el.matches(':focus-visible') || !ring) {
              issues.add(`“${name}” shows no focus`)
              continue
            }
            const { left, right, top, bottom, width } = el.getBoundingClientRect()
            const seen = [top + 3, (top + bottom) / 2, bottom - 3].some((y) =>
              [left + 3, left + width / 2, right - 3].some((x) => {
                const over = document.elementFromPoint(x, y)
                return over && (el.contains(over) || over.contains(el))
              }),
            )
            if (!seen) issues.add(`“${name}” is covered`)
            const edge = parseFloat(ring.outlineOffset) + parseFloat(ring.outlineWidth)
            if (
              el.closest('.site-header') &&
              Math.min(left, top, innerWidth - right, innerHeight - bottom) < edge
            )
              issues.add(`the ring of “${name}” leaves the screen`)
          }
          return [...issues]
        }, safari)
      })
  })

  test('a control in focus has one line around it, never a ring beside a border', async () => {
    for (const colorScheme of ['light', 'dark'])
      await everyPage({ ...desktop, colorScheme }, async (page) => {
        await page.evaluate(() => {
          for (const more of document.querySelectorAll('main details')) more.open = true
        })
        await page.keyboard.press(tab)
        return page.evaluate(doubled)
      })
  })

  test('the player shows where the keyboard is', async (t) => {
    const page = await open(t, desktop, '')
    const focused = () =>
      page.locator('xvp-player').evaluate((node) => node.shadowRoot.activeElement?.id)
    /** The control with the keyboard has a ring that the edge of the player does not cut. */
    const ringed = (id) =>
      page.locator('xvp-player').evaluate((node, selector) => {
        const mark = node.shadowRoot.querySelector(selector)
        const { outlineStyle, outlineColor, outlineWidth, outlineOffset } = getComputedStyle(mark)
        const reach = parseFloat(outlineWidth) + parseFloat(outlineOffset)
        const box = mark.getBoundingClientRect()
        const player = node.getBoundingClientRect()
        return (
          outlineStyle === 'solid' &&
          outlineColor === 'rgb(255, 255, 255)' &&
          box.left - reach >= player.left &&
          box.right + reach <= player.right &&
          box.bottom + reach <= player.bottom
        )
      }, id)
    for (let i = 0; i < 20 && (await focused()) !== 'start'; i++) await page.keyboard.press(tab)
    assert.ok(await ringed('#start'))
    // The large button goes, and the one in the bar takes over.
    await page.keyboard.press('Enter')
    await page.waitForFunction(() => document.querySelector('xvp-player').currentTime > 0)
    assert.equal(await focused(), 'play')
    await page.keyboard.press('k')
    await page.waitForFunction(() => document.querySelector('xvp-player').state === 'paused')
    await page.keyboard.press(tab.replace('Tab', 'Shift+Tab'))
    assert.equal(await focused(), 'seek')
    // The slider itself is unseen. Its knob has the ring.
    assert.ok(await ringed('#rail i'))
    const met = []
    for (;;) {
      await page.keyboard.press(tab)
      const id = await focused()
      if (!id) break
      met.push(id)
      assert.ok(await ringed('#' + id), id)
    }
    const order = 'play,back-ten,forward-ten,mute,volume,time,cc,settings,pip,full'
    assert.equal(met.join(), order)
  })
})
