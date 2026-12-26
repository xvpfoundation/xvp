// Run from apps/site with the local site running and the root Playwright dependency installed.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'
import { createCanvas, loadImage } from '@napi-rs/canvas'
import { unzipSync } from 'fflate'
import axe from 'axe-core'
import { chromium } from '@playwright/test'
import { local } from './origin.mjs'

const brand = new URL('../../brand/', import.meta.url)
const variants = {
  lockup: ['lockup-on-dark', 'lockup-on-light'],
  mono: ['lockup-white', 'lockup-ink'],
  stacked: ['stacked-on-dark', 'stacked-on-light'],
  mark: ['mark', 'mark-teal'],
  single: ['mark-white', 'mark-ink'],
  wordmark: ['wordmark-white', 'wordmark-ink'],
  app: ['app'],
  darkIcon: ['app-dark'],
  tinted: ['app-tinted'],
  favicon: ['favicon'],
}

const guide = local + '/guide/'
const offline = new URL('index.html', brand).href

async function open(t, url = guide, options = {}, args = []) {
  const browser = await chromium.launch({ channel: 'chrome', args })
  t.after(() => browser.close())
  const page = await browser.newPage(options)
  page.setDefaultTimeout(5000)
  await page.goto(url)
  return page
}

async function checkDownload(page, selector, file, name) {
  const link = page.locator(selector)
  assert.equal(await link.getAttribute('href'), file)
  if (page.url().startsWith('file:')) {
    const [opened] = await Promise.all([page.waitForEvent('popup'), link.click()])
    await opened.waitForLoadState()
    assert.equal(opened.url(), new URL(file, brand).href)
    await opened.close()
    return readFileSync(new URL(file, brand))
  }
  assert.equal(await link.getAttribute('download'), name)
  const [download] = await Promise.all([
    page.waitForEvent('download', { timeout: 5000 }),
    page.locator(selector).click(),
  ])
  assert.equal(download.suggestedFilename(), name)
  const data = readFileSync(await download.path())
  assert.ok(data.equals(readFileSync(new URL(file, brand))), file)
  return data
}

for (const url of [guide, offline]) {
  test('every artwork previews and downloads at ' + url, async (t) => {
    const browser = await chromium.launch({ channel: 'chrome' })
    t.after(() => browser.close())
    const errors = []
    async function openGuide() {
      const page = await browser.newPage()
      page.setDefaultTimeout(5000)
      page.on('pageerror', (e) => errors.push(e.message))
      page.on('requestfailed', (req) => errors.push([req.url(), req.failure().errorText]))
      await page.goto(url)
      return page
    }
    let page = await openGuide()
    assert.equal(await page.locator('h1').count(), 1)
    assert.equal(await page.locator('.rule:has(.do):has(.avoid)').count(), 15)
    assert.equal(await page.locator('.rule figure a,.rule [download]').count(), 0)
    for (const id of ['windows', 'linux'])
      assert.equal(await page.locator('#' + id + ' small').textContent(), 'Planned')
    assert.equal(await page.locator('#asset option').count(), Object.keys(variants).length)
    await checkDownload(page, 'a[href="master.svg"]', 'master.svg', 'xvp-master.svg')
    await page.locator('#asset').focus()
    for (const id of ['surface', 'svg', 'png']) {
      await page.keyboard.press('Tab')
      assert.equal(await page.locator(':focus-visible').getAttribute('id'), id)
    }
    const seen = new Set()
    for (const [asset, files] of Object.entries(variants)) {
      // Isolate each artwork so Chrome doesn't throttle a burst of automatic downloads.
      await page.close()
      page = await openGuide()
      await page.selectOption('#asset', asset)
      await page.locator('#art').evaluate((img) => img.decode())
      for (const [index, surface] of ['dark', 'light'].entries()) {
        const variant = files[index] ?? files[0]
        seen.add(variant)
        await page.selectOption('#surface', surface)
        assert.equal(await page.locator('#art').getAttribute('src'), 'svg/' + variant + '.svg')
        await page.locator('#art').evaluate((img) => img.decode())
        assert.equal(await page.locator('#stage.light').count(), index)
        for (const button of await page.locator('.scale button').all()) {
          await button.click()
          assert.equal(await button.getAttribute('aria-pressed'), 'true')
          const size = parseInt(await button.textContent(), 10)
          if (size)
            assert.equal(await page.locator('#art').evaluate((img) => img.clientWidth), size)
        }
        await page.locator('.scale button').first().click()
        for (const ext of ['svg', 'png']) {
          const file = variant + '.' + ext
          const data = await checkDownload(page, '#' + ext, ext + '/' + file, 'xvp-' + file)
          if (ext === 'png')
            assert.equal(
              await page.textContent('#dimensions'),
              'PNG · ' + data.readUInt32BE(16) + ' × ' + data.readUInt32BE(20) + ' px',
            )
        }
      }
    }
    for (const ext of ['png', 'svg']) {
      const files = readdirSync(new URL(ext + '/', brand)).filter((f) => f.endsWith('.' + ext))
      assert.deepEqual(files.sort(), Array.from(seen, (stem) => stem + '.' + ext).sort())
    }
    assert.deepEqual(errors, [])
  })
}

test('site and platform packages contain only the intended artwork', async (t) => {
  const page = await open(t)
  for (const id of ['web', 'ios', 'macos', 'tvos', 'android', 'windows', 'linux'])
    assert.equal(
      await page.locator('#' + id + ' .pack').getAttribute('href'),
      'kits/' + (id === 'macos' ? 'XVP.icns' : 'xvp-' + id + '.zip'),
    )
  const downloads = await page.locator('a.pack, a[href="xvp-flow.zip"]').all()
  assert.equal(downloads.length, 8)
  for (const link of downloads) {
    const href = await link.getAttribute('href')
    const file = href.split('/').pop()
    const [download] = await Promise.all([
      page.waitForEvent('download', { timeout: 5000 }),
      link.click(),
    ])
    assert.equal(download.suggestedFilename(), file)
    const bytes = readFileSync(await download.path())
    if (href.startsWith('kits/')) assert.ok(bytes.equals(readFileSync(new URL(href, brand))), href)
    if (file === 'XVP.icns') {
      assert.ok(bytes.equals(readFileSync(new URL('../macos/XVP.icns', import.meta.url))))
      continue
    }
    const files = unzipSync(bytes)
    const names = Object.keys(files)
    assert.ok(
      names.every((n) => !n.includes('..') && !n.includes('examples/') && !n.startsWith('/')),
    )
    if (file === 'xvp-flow.zip') {
      assert.equal(names.length, 33)
      for (const path of names) assert.ok(readFileSync(new URL(path, brand)).equals(files[path]))
    } else if (file === 'xvp-android.zip') {
      const text = (name) => new TextDecoder().decode(files[name])
      const field = text('res/mipmap-anydpi/xvp.xml').match(
        /background android:drawable="@color\/(\w+)"/,
      )
      assert.ok(text('res/values/xvp.xml').includes(`<color name="${field[1]}">#`))
    } else if (file === 'xvp-web.zip') {
      assert.equal(Buffer.from(files['xvp-touch.png']).readUInt32BE(16), 180)
    } else if (file === 'xvp-windows.zip') {
      const ico = Buffer.from(files['XVP.ico'])
      const sizes = [16, 20, 24, 30, 32, 36, 40, 48, 60, 64, 72, 80, 96, 256]
      assert.equal(ico.readUInt16LE(4), sizes.length)
      for (const [i, size] of sizes.entries()) {
        const entry = 6 + 16 * i
        assert.equal(ico[entry] || 256, size)
        const start = ico.readUInt32LE(entry + 12)
        const data = ico.subarray(start, start + ico.readUInt32LE(entry + 8))
        const stem = 'Assets/AppList.targetsize-' + size
        assert.ok(data.equals(files[stem + '.png']))
        for (const suffix of ['', '_altform-unplated', '_altform-lightunplated']) {
          const img = await loadImage(Buffer.from(files[stem + suffix + '.png']))
          assert.equal(img.width, size)
          assert.equal(img.height, size)
        }
      }
    } else if (file === 'xvp-linux.zip') {
      for (const size of [32, 48, 64, 128, 256, 512]) {
        const img = await loadImage(
          Buffer.from(files['hicolor/' + size + 'x' + size + '/apps/com.xvpfoundation.xvp.png']),
        )
        assert.equal(img.width, size)
        assert.equal(img.height, size)
      }
      assert.ok(names.includes('hicolor/scalable/apps/com.xvpfoundation.xvp.svg'))
      assert.ok(names.includes('hicolor/symbolic/apps/com.xvpfoundation.xvp-symbolic.svg'))
    } else {
      const platform = file === 'xvp-ios.zip' ? 'ios' : 'tvos'
      assert.ok(names.includes('Brand.xcassets/Contents.json'))
      for (const path of names) {
        if (path.startsWith('Sources/')) {
          assert.ok(
            readFileSync(new URL('platforms/tvos/' + path.slice(8), brand)).equals(files[path]),
          )
          continue
        }
        assert.ok(
          readFileSync(new URL('../' + platform + '/' + path, import.meta.url)).equals(files[path]),
        )
      }
    }
  }
})

test('the index leads to every part and marks it', async (t) => {
  const page = await open(t, guide, { reducedMotion: 'reduce' })
  for (const [width, height] of [
    [320, 680],
    [820, 390],
    [1150, 800],
    [1920, 1080],
    [3840, 2160],
  ]) {
    await page.setViewportSize({ width, height })
    const small = page.locator('.index-small > summary:visible')
    if (await small.count()) await small.click()
    const links = await page.locator(':is(.guide-index, .index-small) a:visible').all()
    assert.equal(links.length, (await small.count()) ? 4 : 15)
    for (const link of links) {
      const hash = await link.getAttribute('href')
      await link.click()
      await page.waitForURL('**/' + hash)
      await page
        .locator(`.guide-index [href="${hash}"][aria-current]`)
        .waitFor({ state: 'attached' })
      const { top, bar } = await page.locator(hash).evaluate((el) => ({
        top: el.getBoundingClientRect().top,
        bar: document.querySelector('.site-header').getBoundingClientRect().bottom,
      }))
      assert.ok(top >= bar - 1 && top < height, width + ' ' + hash)
    }
    if (await small.count()) await small.click()
  }
})

test('a color copies its hex value, or selects it when there is no clipboard', async (t) => {
  const page = await open(t)
  // Exercise copying without touching the workstation clipboard.
  await page.evaluate(() => {
    const writeText = async (hex) => (window.copied = hex)
    Object.defineProperty(navigator, 'clipboard', { value: { writeText } })
  })
  for (const swatch of await page.locator('.palette button').all()) {
    await swatch.press('Enter')
    const hex = await swatch.locator('code').textContent()
    assert.equal(await page.evaluate(() => window.copied), hex)
    assert.equal(await page.locator('.copy-status').textContent(), 'Copied ' + hex)
    assert.equal(await page.locator('.palette [data-copied] code').textContent(), hex)
  }
  await page.evaluate(() => {
    navigator.clipboard.writeText = async () => {
      throw new Error('unavailable')
    }
  })
  await page.locator('.palette button').first().click()
  assert.equal(await page.evaluate(() => String(window.getSelection())), '#67F9D1')
})

test('examples lead to the matching artwork and support browser Back', async (t) => {
  // A page change that is still moving swallows a click.
  const page = await open(t, guide, { reducedMotion: 'reduce' })
  for (const url of [guide, offline]) {
    await page.goto(url + '#usage')
    const links = page.locator('.example-link')
    assert.equal(await links.count(), 15)
    for (const link of await links.all()) {
      const [expected, before] = await link.evaluate((a) => {
        a.scrollIntoView({ block: 'center' })
        const rule = a.closest('.rule')
        const index = Array.from(rule.querySelectorAll('.example-link')).indexOf(a)
        return [rule.querySelectorAll('.do img')[index].getAttribute('src'), scrollY]
      })
      await link.click()
      await page.waitForURL('**#artwork')
      assert.equal(await page.locator('#art').getAttribute('src'), expected)
      await page.goBack()
      await page.waitForURL('**#usage')
      await page.waitForFunction((y) => Math.abs(scrollY - y) < 3, before)
    }
  }
})

test('both sides of every comparison have visible detail', async (t) => {
  const page = await open(t)
  for (const width of [320, 1280]) {
    await page.setViewportSize({ width, height: 800 })
    // A full-page screenshot can reflow the document and invalidate viewport coordinates.
    const samples = await page.locator('.sample').all()
    assert.equal(samples.length, 30)
    for (const sample of samples) {
      const description = await sample.evaluate((el) => {
        el.scrollIntoView({ block: 'center' })
        return (
          el.closest('.rule').querySelector('h3').textContent + ' ' + el.parentElement.className
        )
      })
      const shot = await loadImage(await sample.screenshot())
      const ctx = createCanvas(shot.width, shot.height).getContext('2d')
      ctx.drawImage(shot, 0, 0)
      // Exclude the rounded corners so an empty proof fails.
      const { data } = ctx.getImageData(12, 12, shot.width - 24, shot.height - 24)
      let low = 255,
        high = 0
      for (let i = 0; i < data.length; i += 4) {
        const light = 0.21 * data[i] + 0.72 * data[i + 1] + 0.07 * data[i + 2]
        low = Math.min(low, light)
        high = Math.max(high, light)
      }
      assert.ok(high - low > 24, width + ' ' + description)
    }
  }
})

test('all Top Shelf crops keep solid green edges and one centered logo', async () => {
  const tv = unzipSync(readFileSync(new URL('kits/xvp-tvos.zip', brand)))
  const banners = Object.keys(tv).filter((file) => file.includes('/Shelf') && file.endsWith('.png'))
  assert.equal(banners.length, 4)
  for (const file of banners) {
    const [, w, s] = file.match(/Shelf(1920|2320)\.imageset\/art@(1|2)x.png$/)
    const img = await loadImage(Buffer.from(tv[file]))
    const width = Number(w) * Number(s)
    const height = 720 * Number(s)
    assert.equal(img.width, width)
    assert.equal(img.height, height)
    const ctx = createCanvas(width, height).getContext('2d')
    ctx.drawImage(img, 0, 0)
    const pixels = ctx.getImageData(0, 0, width, height).data
    let mint = 0,
      white = 0
    for (let y = 0; y < height; y++) {
      for (let x = 0; x < width; x++) {
        const p = 4 * (y * width + x)
        if (
          pixels[p] === 16 &&
          pixels[p + 1] === 46 &&
          pixels[p + 2] === 42 &&
          pixels[p + 3] === 255
        )
          continue
        if (Math.abs(x - width / 2) > 332 * s || Math.abs(y - height / 2) > 100 * s)
          assert.fail(file + ' unexpected detail at ' + x + ',' + y)
        if (pixels[p] === 103 && pixels[p + 1] === 249) mint++
        if (pixels[p] === 250 && pixels[p + 1] === 249) white++
      }
    }
    assert.ok(mint > 10000 && white > 10000, file)
    if (w === '2320' && s === '1')
      assert.ok(readFileSync(new URL('examples/tv-shelf.png', brand)).equals(tv[file]))
  }
})

test('keyboard selections, preview sizes and shared links', async (t) => {
  const page = await open(t)
  // The first letter picks the only choice that starts with it. No system menu opens.
  await page.locator('#asset').press('f')
  await page.locator('#surface').press('l')
  await page.waitForURL('**?art=favicon&surface=light#artwork')
  await page.locator('.scale button').nth(1).press('Space')
  assert.equal(await page.locator('#art').evaluate((e) => e.clientWidth), 16)
  await page.reload()
  assert.equal(await page.inputValue('#asset'), 'favicon')
  assert.equal(await page.inputValue('#surface'), 'light')
  assert.equal(await page.locator('#png').getAttribute('href'), 'png/favicon.png')
  await page.goto(guide + '?art=unknown&surface=unknown#artwork')
  assert.equal(await page.locator('#art').getAttribute('src'), 'svg/lockup-on-dark.svg')
})

test('without scripting, the guide still exposes the artwork and platform files', async (t) => {
  const page = await open(t, guide, { javaScriptEnabled: false })
  for (const url of [guide, offline]) {
    await page.goto(url)
    assert.equal(
      await page
        .locator('.tools select:visible,.example-link:visible,.scale:visible,.copy-tip:visible')
        .count(),
      0,
    )
    assert.equal(await page.locator('.tools a:visible').count(), 2)
    assert.equal(await page.locator('a.pack:visible').count(), 7)
    assert.equal(await page.locator('.palette button:disabled code:visible').count(), 5)
  }
})

for (const url of [guide, offline]) {
  test('names, contrast and forced colors at ' + url, async (t) => {
    const page = await open(t, url, { reducedMotion: 'reduce' })
    await page.locator('#asset').selectOption('single')
    await page.locator('#surface').selectOption('light')
    const name = /^(Open|Download) SVG · One-color symbol · Ink/
    assert.equal(await page.getByRole('link', { name }).count(), 1)
    // Scan with a choice made and everything open. The site's own scan sees the page at rest.
    await page.addScriptTag({ content: axe.source })
    await page.evaluate(() => document.querySelector('.index-small')?.setAttribute('open', ''))
    for (const width of [320, 1280]) {
      await page.setViewportSize({ width, height: 800 })
      const { violations } = await page.evaluate(() => window.axe.run())
      const findings = violations.map((v) => [v.id, v.nodes.map((n) => n.target)])
      assert.deepEqual(findings, [], width + ' ' + JSON.stringify(findings))
    }
    await page.emulateMedia({ forcedColors: 'active' })
    await page.locator('#asset').focus()
    await page.keyboard.press('Tab')
    assert.equal(await page.locator(':focus-visible').getAttribute('id'), 'surface')
    const style = (selector, property) =>
      page.locator(selector).evaluate((el, key) => getComputedStyle(el)[key], property)
    assert.equal(await style('#surface', 'transitionDuration'), '0s')
    assert.equal(await style('.scale [aria-pressed=true]', 'textDecorationLine'), 'underline')
  })

  test('the guide reflows with enlarged type and wide text spacing at ' + url, async (t) => {
    const issues = []
    for (const size of [16, 20, 24, 32]) {
      // The text size that a reader sets in the browser. Breakpoints follow it too.
      const args = ['--blink-settings=defaultFontSize=' + size]
      const page = await open(t, url, { hasTouch: true, reducedMotion: 'reduce' }, args)
      await page.locator('#asset').selectOption('single')
      await page.locator('#art').evaluate((img) => img.decode())
      await page.evaluate(() => document.querySelector('.index-small')?.setAttribute('open', ''))
      for (const spacing of url === guide ? ['', 'spaced'] : ['']) {
        if (spacing)
          await page.addStyleTag({
            content: `
              * { letter-spacing: 0.12em !important; word-spacing: 0.16em !important; line-height: 1.5 !important; }
              p { margin-block-end: 2em !important; }`,
          })
        for (const width of [
          320, 360, 390, 412, 540, 568, 700, 780, 801, 860, 920, 981, 1024, 1280, 1440, 1920, 3840,
        ]) {
          await page.setViewportSize({ width, height: 800 })
          const found = await page.locator('main').evaluate((main, pixels) => {
            const failures = new Set()
            if (document.documentElement.scrollWidth > innerWidth) failures.add('overflow')
            // The offline copy has fixed sizes for small text and links.
            const site = document.querySelector('.site-header')
            const { left, right } = main.getBoundingClientRect()
            for (const el of main.querySelectorAll(
              'a,button,select,summary,.guide-index,.rule figcaption,.palette,.tools,.formats',
            )) {
              const r = el.getBoundingClientRect()
              if (!r.width) continue
              const name = el.id || el.className || el.textContent.trim().slice(0, 15)
              if (r.left < left - 1 || r.right > right + 1) failures.add('outside ' + name)
              // An index that is taller than the window scrolls by itself.
              const tall =
                getComputedStyle(el).overflowY !== 'auto' && el.scrollHeight - el.clientHeight
              if (el.scrollWidth > el.clientWidth + 1 || tall > 2) failures.add('clipped ' + name)
              const target = el.matches('button,select,summary,nav a,.index-small a')
              if (site && target && innerWidth < 1024 && Math.min(r.height, r.width) < 44)
                failures.add('small ' + name)
            }
            const text = (el) => parseFloat(getComputedStyle(el).fontSize)
            for (const el of main.querySelectorAll('.palette code, #dimensions'))
              if (site && text(el) < text(main) * 0.8) failures.add('undersized ' + el.textContent)
            for (const img of document.images) {
              if (!img.naturalWidth) failures.add('missing ' + img.src)
              const logo = img.closest('.do') && /lockup|stacked|wordmark/.test(img.src)
              if (logo && img.clientWidth && img.clientWidth < 80) failures.add('tiny ' + img.src)
            }
            // At the normal text size a comparison stands side by side.
            for (const rule of pixels === 16 ? main.querySelectorAll('.rule') : []) {
              const [yes, no] = [...rule.querySelectorAll('.sample')].map((el) =>
                el.getBoundingClientRect(),
              )
              if (yes.right >= no.left || yes.top !== no.top)
                failures.add('stacked ' + rule.querySelector('h3').textContent)
            }
            return [...failures]
          }, size)
          if (found.length) issues.push([width, size, spacing, ...found].join(' | '))
        }
      }
      await page.context().browser().close()
    }
    assert.deepEqual(issues, [])
  })
}

test('keyboard focus stays visible throughout the guide', async (t) => {
  const page = await open(t)
  for (const width of [320, 1280]) {
    await page.setViewportSize({ width, height: 720 })
    await page.goto(guide)
    const count = await page
      .locator('a:visible,button:visible,select:visible,summary:visible')
      .count()
    assert.ok(count >= 50)
    for (let i = 0; i < count; i++) {
      await page.keyboard.press('Tab')
      const issue = await page.evaluate(() => {
        const el = document.activeElement
        const rect = el.getBoundingClientRect()
        const point = document.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2)
        if (
          !el.matches(':focus-visible') ||
          getComputedStyle(el).outlineStyle === 'none' ||
          !el.contains(point)
        )
          return [el.outerHTML.slice(0, 120), point?.outerHTML.slice(0, 85), rect.top]
        return null
      })
      assert.equal(issue, null, width + ' step ' + i + ' ' + JSON.stringify(issue))
    }
  }
})
