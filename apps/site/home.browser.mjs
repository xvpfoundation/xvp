// Run with the local preview, root Playwright dependency and Google Chrome.
import { test } from 'node:test'
import { execFileSync } from 'node:child_process'
import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'
import { chromium } from '@playwright/test'
import { latest } from './data/releases.mjs'
import { local } from './origin.mjs'

const origin = local + '/'
const mixes = ['Music and sea', 'Sea and signals', 'English narration', 'السرد العربي']
const phone = { viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true }

/** A page in a browser of its own, which can open others. A script error fails the test. */
async function open(t, options = {}) {
  const browser = await chromium.launch({ channel: 'chrome' })
  const errors = []
  t.after(async () => {
    await browser.close()
    assert.deepEqual(errors, [])
  })
  const another = async (own) => {
    const page = await browser.newPage(own)
    page.setDefaultTimeout(7500)
    page.on('pageerror', (error) => errors.push(error.message))
    return Object.assign(page, { another })
  }
  return another(options)
}
/** The page never scrolls sideways. Chrome's phone mode widens innerWidth to fit an overflow. */
async function fits(page, note = page.url()) {
  // A stable scrollbar gutter can leave less room than the viewport.
  const [viewport, layout, content] = await page.evaluate(() => {
    const root = document.documentElement
    return [innerWidth, root.offsetWidth, root.scrollWidth]
  })
  assert.equal(viewport, page.viewportSize().width, note)
  assert.ok(layout <= viewport, note)
  assert.equal(content, layout, note)
  return layout
}
/** What FFmpeg writes. Options are words with spaces between them, or lists. */
const ffmpeg = (...options) =>
  execFileSync(
    'ffmpeg',
    options.flatMap((part) => (typeof part === 'string' ? part.split(' ') : part)),
  )
/** A button leads to a player. */
const offers = async (button, { url }, note) =>
  assert.equal(await button.getAttribute('href'), url, note)
const texts = (scope, selector) => scope.locator(selector).allTextContents()
const box = (page, selector) => page.locator(selector).boundingBox()
/** The part of the window that the header leaves free starts here. */
const below = async (page) => (await box(page, '.site-header')).height - 1
/** A click that does not scroll first, as those of a locator can. */
async function press(page, selector) {
  const { x, y, width, height } = await box(page, selector)
  await page.mouse.click(x + width / 2, y + height / 2)
}
/** Every file of the opening picture that a page can choose from. */
const posters = async (page) =>
  new Set((await page.content()).match(/\/night-signal-start[\w-]*\.(avif|jpg)/g))
/** Ask the player element something. The parts of its interface have ids in its shadow root,
 * which locators reach too. */
const ask = (page, question, detail) => page.locator('xvp-player').evaluate(question, detail)
const at = (page) => ask(page, (node) => node.currentTime)
/** Wait until the playhead is past a time. */
const past = (page, seconds) =>
  page.waitForFunction((from) => document.querySelector('xvp-player').currentTime > from, seconds)
const becomes = (page, state) =>
  page.waitForFunction((wanted) => document.querySelector('xvp-player').state === wanted, state)
/** The smallest sample that fills the picture. The displays of these tests have one pixel each. */
async function auto(page) {
  const { height } = await box(page, 'xvp-player')
  return [360, 480, 720].find((size) => size >= height * 0.9) ?? 1080
}
/** A picture with this many lines is on screen, and the video is past a time. */
const playing = (page, height, time = -1) =>
  page.waitForFunction(
    ([high, after]) => {
      const { player, state, currentTime } = document.querySelector('xvp-player')
      const shown = !['idle', 'loading', 'error'].includes(state)
      return shown && player.playback.height === high && currentTime > after
    },
    [height, time],
    { timeout: 15000 },
  )
/** Play or pause with the button, which hides while the video plays. */
async function toggle(page) {
  await page.locator('#stage').hover({ position: { x: 32, y: 32 } })
  await page.locator('#play').click()
}

/** Open one page of the settings menu. */
async function openSetting(page, ...names) {
  await page.locator('#settings').click()
  for (const name of names) await page.getByRole('menuitem', { name }).click()
}
/** Choose one entry of a settings page, which closes the menu. */
async function choose(page, setting, name) {
  await openSetting(page, setting)
  await page.getByRole('menuitemradio', { name, exact: true }).click()
  await page.locator('#menu').waitFor({ state: 'hidden' })
}
/** The chosen value that a row of the settings menu shows. */
async function chosen(page, name) {
  await page.locator('#settings').click()
  const value = await page.getByRole('menuitem', { name }).locator('small').textContent()
  await page.keyboard.press('Escape')
  await page.locator('#menu').waitFor({ state: 'hidden' })
  return value
}
const cue = (page, pattern) =>
  page.waitForFunction(
    (source) =>
      new RegExp(source).test(
        document.querySelector('xvp-player').shadowRoot.querySelector('[data-xvp-captions]')
          ?.textContent,
      ),
    pattern,
  )
/** What the page has asked the network for that belongs to the engine or to a video. */
function heavy(page) {
  const requests = []
  page.on('request', (request) => {
    const [, name] =
      /([^/]+\.(?:mp4|wasm)|sdk\/(?:build\/[a-f0-9]{64}\/)?index\.js)/.exec(request.url()) ?? []
    if (name) requests.push(name)
  })
  return requests
}

for (const width of [1440, 390, 320])
  test(`the sample plays with every choice of its menu at ${width} px`, async (t) => {
    const small = width < 600
    const page = await open(t, {
      ...(small ? phone : {}),
      viewport: { width, height: small ? 844 : 900 },
      reducedMotion: small ? 'reduce' : 'no-preference',
    })
    const requests = heavy(page)
    await page.goto(origin)
    await fits(page)
    // Before the first press there is only a picture and a button.
    assert.ok(await page.locator('xvp-player picture').isVisible())
    assert.equal(await page.locator('#stage button:visible').count(), 1)
    assert.deepEqual(requests, [])
    const start = page.getByRole('button', { name: 'Play video' })
    await start[small ? 'tap' : 'click']()
    await past(page, 0.3)
    assert.ok((await at(page)) < 2, 'The sample should play from the beginning')
    assert.equal(await page.locator('#heading').textContent(), 'Sample video')
    assert.equal(await page.locator('#duration').textContent(), '1:00')
    await toggle(page)
    await becomes(page, 'paused')
    assert.ok(await page.locator('xvp-player picture').isHidden())
    const frame = await box(page, 'xvp-player')
    assert.ok(Math.abs(frame.width - (frame.height * 16) / 9) < 1)
    assert.deepEqual(await box(page, '#screen canvas'), frame)
    if (small) assert.equal(frame.width, width)
    // Every control is on the picture, and none is cut.
    for (const control of await page.locator('#controls button:visible, #timeline').all()) {
      const { x, y, width: wide, height: high } = await control.boundingBox()
      const name = (await control.getAttribute('aria-label')) ?? 'timeline'
      assert.ok(x >= frame.x && x + wide <= frame.x + frame.width, name)
      assert.ok(y >= frame.y && y + high <= frame.y + frame.height, name)
    }
    await openSetting(page, 'More')
    await page.getByRole('menuitemcheckbox', { name: 'Statistics' }).click()
    await page.keyboard.press('Escape')
    const statistics = page.locator('#metrics')
    assert.match(await statistics.textContent(), /WebCodecs|FFmpeg|WASM/i)
    await fits(page)
    await statistics.getByRole('button', { name: 'Close' }).click()
    assert.ok(await statistics.isHidden())
    const before = await at(page)
    // The first step can stay within the first picture. The second cannot.
    await page.locator('#stage').press('.')
    await page.locator('#stage').press('.')
    await past(page, before)
    await openSetting(page, 'Sound')
    assert.deepEqual(await page.getByRole('menuitemradio').allTextContents(), mixes)
    await page.keyboard.press('Escape')
    for (const label of mixes.slice(1)) {
      await choose(page, 'Sound', label)
      assert.equal(await chosen(page, 'Sound'), label)
    }
    await choose(page, 'Speed', '0.5×')
    await openSetting(page, 'Chapters')
    await page.getByRole('menuitem', { name: 'The answer' }).click()
    await page.waitForFunction(() => document.querySelector('xvp-player').currentTime === 36)
    await choose(page, 'Subtitles', 'English')
    await cue(page, '[a-z]')
    await choose(page, 'Subtitles', 'العربية')
    await cue(page, '[\\u0600-\\u06ff]')
    // Another size goes on in the same place, with the same choices.
    const best = await auto(page)
    for (const height of [360, 480, 720, 1080].filter((size) => size !== best).concat(0)) {
      await choose(page, 'Quality', height ? height + 'p' : 'Auto')
      await playing(page, height || best)
      assert.equal(await at(page), 36)
      assert.equal(await chosen(page, 'Quality'), height ? height + 'p' : `Auto · ${best}p`)
      assert.equal(await chosen(page, 'Sound'), 'السرد العربي')
      assert.equal(await chosen(page, 'Speed'), '0.5×')
      await cue(page, '[\\u0600-\\u06ff]')
    }
    // The scan of all pages sees the player before it plays. This is the one with a picture.
    await page.addScriptTag({ path: 'node_modules/axe-core/axe.min.js' })
    const violations = await page.evaluate(async () =>
      (await axe.run()).violations.map((v) => [v.id, v.nodes.map((n) => n.target)]),
    )
    assert.deepEqual(violations, [])
  })

test('the line above the player gives the real wait for the first picture', async (t) => {
  const page = await open(t, { viewport: { width: 1280, height: 900 } })
  await page.goto(origin)
  const line = page.locator('#first-picture')
  const invitation = await line.textContent()
  assert.equal(invitation, 'This is XVP, running in your browser. Press play.')
  /** Time the next wait from outside: from an event to the first light in a new canvas. */
  const clocked = (type) =>
    page.evaluate((event) => {
      const pixel = new OffscreenCanvas(1, 1).getContext('2d', { willReadFrequently: true })
      const { shadowRoot } = document.querySelector('xvp-player')
      const find = () => shadowRoot.querySelector('#screen canvas')
      const old = find()
      window.waited = undefined
      const start = () => {
        const from = performance.now()
        const look = () => {
          const canvas = find()
          if (canvas && canvas !== old && canvas.width > 1) {
            pixel.drawImage(canvas, 0, 0, 1, 1)
            const [red, green, blue] = pixel.getImageData(0, 0, 1, 1).data
            if (red + green + blue > 60) return (window.waited = performance.now() - from)
          }
          requestAnimationFrame(look)
        }
        look()
      }
      addEventListener(event, start, { capture: true, once: true })
    }, type)
  const told = async (pattern, least) => {
    await line.locator('strong').waitFor()
    const [, number] = pattern.exec(await line.textContent()) ?? []
    assert.ok(number, await line.textContent())
    const wait = Number(number.replaceAll(',', ''))
    const waited = await page.evaluate(() => window.waited)
    assert.ok(wait >= least, `${wait} ms is less than the ${least} ms that the server took`)
    if (waited) assert.ok(Math.abs(wait - waited) < 60, `The page says ${wait}, not ${waited}`)
  }
  const pressed = /^On screen ([\d,]+) ms after you pressed play, on this device\.$/

  // A slow server is part of the wait.
  await page.route('**/*.mp4', async (route) => {
    await new Promise((done) => setTimeout(done, 1100))
    // The player can have given it up meanwhile.
    await route.continue().catch(() => {})
  })
  await clocked('click')
  await page.locator('#start').click()
  await told(pressed, 1100)
  await page.unroute('**/*.mp4')
  // Going on after a pause is no new start.
  const first = await line.textContent()
  await page.keyboard.press('k')
  await becomes(page, 'paused')
  await page.keyboard.press('k')
  await past(page, (await at(page)) + 0.2)
  assert.equal(await line.textContent(), first)

  await clocked('change')
  await page.locator('#video-file').setInputFiles('dist/night-signal-360.mp4')
  await told(/^Your video was ready in ([\d,]+) ms, on this device\.$/, 1)
  await page.getByRole('button', { name: 'Back to the sample' }).click()
  assert.equal(await line.textContent(), invitation)

  // Going back in the very moment that shows a file claims nothing about the sample.
  await ask(page, (node) => {
    const leave = () => {
      if (node.state === 'idle' || node.state === 'loading') return
      node.removeEventListener('statechange', leave)
      document.querySelector('#back-to-sample').click()
    }
    node.addEventListener('statechange', leave)
  })
  await page.locator('#video-file').setInputFiles('dist/night-signal-360.mp4')
  await page.locator('#back-to-sample').waitFor({ state: 'hidden' })
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => setTimeout(done))))
  assert.equal(await line.textContent(), invitation)

  // The time that a visitor needs to read an error is no part of the next wait.
  await page.route('**/*.mp4', (route) => route.abort())
  await page.locator('#start').click()
  const retry = page.getByRole('button', { name: 'Try again' })
  await retry.waitFor()
  await page.waitForTimeout(1500)
  await page.unroute('**/*.mp4')
  await clocked('click')
  await retry.click()
  await told(pressed, 1)
})

test('the page goes dark while the player plays and the visitor can see it', async (t) => {
  const page = await open(t, { viewport: { width: 1280, height: 900 }, colorScheme: 'light' })
  await page.goto(origin)
  const paint = (selector) =>
    page.locator(selector).evaluate((node) => getComputedStyle(node).backgroundColor)
  const light = await paint('body')
  const turns = (color) =>
    page.waitForFunction(
      (wanted) => getComputedStyle(document.body).backgroundColor === wanted,
      color,
    )
  await page.locator('#start').click()
  await turns('rgb(5, 5, 7)')
  await page.locator('#engine-title').scrollIntoViewIfNeeded()
  await page.evaluate(() => scrollBy(0, innerHeight))
  await turns(light)
  await page.evaluate(() => scrollTo(0, 0))
  await turns('rgb(5, 5, 7)')
  await page.keyboard.press('k')
  await turns(light)
  await page.keyboard.press('k')
  await turns('rgb(5, 5, 7)')
  // The sample that waits for its first press leaves the page as it is.
  await page.locator('#video-file').setInputFiles('dist/night-signal-360.mp4')
  await page.getByRole('button', { name: 'Back to the sample' }).click()
  await turns(light)
})

test('play brings the whole player with its controls into view', async (t) => {
  for (const reducedMotion of ['no-preference', 'reduce']) {
    // The window of a small laptop.
    const page = await open(t, { viewport: { width: 1280, height: 720 }, reducedMotion })
    await page.goto(origin)
    const { y, height } = await box(page, 'xvp-player')
    assert.ok(y + height > 720)
    await page.locator('#start').click()
    await page.waitForFunction(() => {
      const { top, bottom } = document.querySelector('xvp-player').getBoundingClientRect()
      const header = document.querySelector('.site-header').offsetHeight
      return bottom <= innerHeight && top >= header - 32
    })
    // Going on after a pause moves nothing.
    await becomes(page, 'playing')
    await page.keyboard.press('k')
    await becomes(page, 'paused')
    await page.evaluate(() => scrollTo({ top: 0, behavior: 'instant' }))
    await page.keyboard.press('k')
    await becomes(page, 'playing')
    await page.waitForTimeout(300)
    assert.equal(await page.evaluate(() => scrollY), 0)
  }
})

test('sample quality follows the player, respects manual choices and recovers from a failed switch', async (t) => {
  const page = await open(t, { viewport: { width: 500, height: 800 } })
  page.setDefaultTimeout(10000)
  const requests = heavy(page)
  const samples = () => new Set(requests.filter((name) => name.endsWith('.mp4')))
  await page.goto(origin)
  await page.locator('#start').click()
  await playing(page, 360, 0.2)
  await toggle(page)
  await becomes(page, 'paused')
  // A window that grows a lot brings a better picture, in the same place.
  const before = await at(page)
  await page.setViewportSize({ width: 1440, height: 900 })
  await playing(page, 720)
  assert.equal(await auto(page), 720)
  assert.ok(Math.abs((await at(page)) - before) < 0.1)
  // One that shrinks keeps the better one.
  await page.setViewportSize({ width: 500, height: 800 })
  await page.waitForTimeout(800)
  assert.equal(await chosen(page, 'Quality'), 'Auto · 720p')
  // What a visitor chose stays, whatever the size.
  await choose(page, 'Quality', '480p')
  await playing(page, 480)
  await page.setViewportSize({ width: 1360, height: 900 })
  await page.locator('#full').click()
  await page.waitForFunction(() => !!document.fullscreenElement)
  await page.waitForTimeout(800)
  assert.equal(await chosen(page, 'Quality'), '480p')
  assert.deepEqual(
    [...samples()],
    ['night-signal-360.mp4', 'night-signal.mp4', 'night-signal-480.mp4'],
  )
  await page.locator('#full').click()
  await page.waitForFunction(() => !document.fullscreenElement)
  await choose(page, 'Subtitles', 'English')
  await choose(page, 'Sound', 'English narration')
  // A size that does not come leaves the one that played.
  await page.route('**/night-signal-360.mp4', (route) => route.abort())
  const last = await at(page)
  await choose(page, 'Quality', '360p')
  await page.locator('#bump').getByText('Can’t play 360p').waitFor()
  await playing(page, 480)
  assert.ok(Math.abs((await at(page)) - last) < 0.1)
  assert.equal(await chosen(page, 'Quality'), '480p')
  assert.equal(await chosen(page, 'Subtitles'), 'English')
  assert.equal(await chosen(page, 'Sound'), 'English narration')
})

test('the player shares the page: its keys, its errors and a hidden tab', async (t) => {
  const page = await open(t, { viewport: { width: 1280, height: 900 } })
  await page.goto(origin)
  // Without the focus, every key belongs to the page.
  const taken = () =>
    page.evaluate(() => {
      window.taken = undefined
      const note = (event) => (window.taken = event.defaultPrevented)
      addEventListener('keydown', note, { once: true })
    })
  await taken()
  await page.keyboard.press('k')
  assert.equal(await page.evaluate(() => window.taken), false)
  assert.equal(await ask(page, (node) => node.state), 'idle')

  // A failed video can be tried again, or opened on its own.
  await page.route('**/*.mp4', (route) => route.abort())
  await page.locator('#start').click()
  const retry = page.getByRole('button', { name: 'Try again' })
  await retry.waitFor()
  const original = page.getByRole('link', { name: 'Open the MP4' })
  assert.ok(await original.isVisible())
  await page.unroute('**/*.mp4')
  await retry.click()
  await past(page, 0.3)
  assert.ok((await retry.isHidden()) && (await original.isHidden()))

  // The click left the keys with the player.
  await page.keyboard.press('5')
  await past(page, 29)
  await taken()
  await page.keyboard.press('PageDown')
  assert.equal(await page.evaluate(() => window.taken), false)
  await page.evaluate(() => scrollTo(0, 0))

  // Someone who leaves the tab still hears the sample, as from any other video.
  const hide = (hidden) =>
    page.evaluate((state) => {
      Object.defineProperty(document, 'hidden', { configurable: true, get: () => state })
      document.dispatchEvent(new Event('visibilitychange'))
    }, hidden)
  await hide(true)
  await past(page, (await at(page)) + 0.3)
  // Nobody misses a silent one. It goes on with the visitor.
  await hide(false)
  await page.keyboard.press('m')
  await hide(true)
  await becomes(page, 'paused')
  await hide(false)
  await becomes(page, 'playing')
})

test('local videos use the SDK without transmitting the file or its name', async (t) => {
  const page = await open(t, { viewport: { width: 1024, height: 880 } })
  await page.goto(origin)
  const invitation = await page.locator('#first-picture').textContent()

  // The SDK bundle, the favicon and another size of the site's poster can load meanwhile.
  const { current } = JSON.parse(readFileSync('dist/sdk/runtime.json'))
  const root = '/sdk/build/' + current.id
  const bundle = readdirSync('dist/sdk/assets').map((file) => root + '/assets/' + file)
  const own = [root + '/index.js', '/guide/svg/favicon.svg', ...bundle, ...(await posters(page))]
  const allowed = new Set(own.map((path) => local + path))
  const unexpected = []
  await page.context().route('**/*', (route) => {
    const request = route.request()
    // WebKit reports the SDK's own blob addresses too. They stay in the page.
    if (request.url().startsWith('blob:' + origin)) return route.continue()
    if (
      request.method() !== 'GET' ||
      request.postDataBuffer() !== null ||
      // Bundlers must leave workers in files of their own.
      !allowed.has(request.url().replace(/\?no-inline$/, '')) ||
      JSON.stringify(request.headers()).includes('private-test')
    ) {
      unexpected.push([request.method(), request.url().slice(0, 120)])
      return route.abort()
    }
    return route.continue()
  })
  const clip = 'src/articles/how-video-works/clips/h264-aac.mp4'
  const buffer = readFileSync(clip)
  const name = 'private-test <b>name</b>'
  /** Drop the clip on the player, once for each name. */
  const drop = async (...names) => {
    const dataTransfer = await page.evaluateHandle(
      ({ base64, titles }) => {
        const data = new DataTransfer()
        const bytes = Uint8Array.from(atob(base64), (c) => c.charCodeAt(0))
        for (const title of titles)
          data.items.add(new File([bytes], title + '.mp4', { type: 'video/mp4' }))
        return data
      },
      { base64: buffer.toString('base64'), titles: names },
    )
    await page.locator('xvp-player').dispatchEvent('dragover', { dataTransfer })
    assert.ok(await page.locator('.drop-target').isVisible())
    await page.locator('xvp-player').dispatchEvent('drop', { dataTransfer })
    await dataTransfer.dispose()
    assert.ok(await page.locator('.drop-target').isHidden())
  }
  await drop(name)
  /** The file is on screen and moves. A length tells which file it is. */
  const moving = (length = 0) =>
    page.waitForFunction((seconds) => {
      const { state, currentTime, duration } = document.querySelector('xvp-player')
      return state === 'playing' && currentTime > 0.1 && (!seconds || duration === seconds)
    }, length)
  await moving(4)
  await toggle(page)
  await becomes(page, 'paused')
  assert.equal(await page.locator('#heading').textContent(), name)
  assert.equal(await page.locator('#duration').textContent(), '0:04')
  assert.equal(await page.locator('#cc:visible, xvp-player picture:visible').count(), 0)
  await page.locator('#timeline').hover()
  await page.locator('#peek canvas:visible').waitFor()
  await page.locator('#play').hover()
  await page.locator('#peek').waitFor({ state: 'hidden' })
  // One picture, one sound track and no subtitles leave little to choose.
  await page.locator('#settings').click()
  assert.equal(
    (await texts(page, '#menu button > span')).join(),
    'Playback speed,Sound,Subtitles,More',
  )
  await page.keyboard.press('Escape')

  // A subtitle file on its own must not replace the movie.
  const captions = ffmpeg('-v error -i ../../testdata/sup.mkv -map 0:s:0 -c copy -f sup pipe:1')
  const transfer = await page.evaluateHandle(
    (bytes) => {
      const data = new DataTransfer()
      data.items.add(new File([Uint8Array.from(bytes)], 'private-test.SUP'))
      return data
    },
    [...captions],
  )
  await page.locator('xvp-player').dispatchEvent('drop', { dataTransfer: transfer })
  await transfer.dispose()
  await page.locator('[data-xvp-bitmap]').waitFor()
  assert.equal(await page.locator('#heading').textContent(), name)
  await becomes(page, 'paused')

  /** The clip once more, changed by FFmpeg. */
  const made = (...options) =>
    ffmpeg(`-v error -i ${clip}`, options, '-movflags frag_keyframe+empty_moov -f mp4 pipe:1')
  const input = page.locator('#video-file')
  const file = (title, bytes, mimeType = 'video/mp4') => {
    return { name: 'private-test-' + title, mimeType, buffer: bytes }
  }
  const give = (...one) => input.setInputFiles(file(...one))
  const angles = ['-map', '0:v', '-map', '0:v', '-map', '0:a', '-c', 'copy']
  await give('angles.mp4', made(...angles, '-c:v:1', 'libx264', '-filter:v:1', 'scale=320:180'))
  await moving()
  await toggle(page)
  await openSetting(page, 'Camera angle')
  const pictures = page.getByRole('menuitemradio')
  assert.equal(await pictures.count(), 2)
  await pictures.nth(1).click()
  await playing(page, 180)
  await give('portrait.mp4', made('-an', '-vf', 'transpose=1', '-c:v', 'libx264'))
  await moving()
  const upright = await box(page, 'xvp-player')
  assert.ok(Math.abs(upright.width - (upright.height * 9) / 16) < 1)
  for (const [width, height] of [
    [390, 844],
    [844, 390],
    [320, 800],
  ]) {
    await page.setViewportSize({ width, height })
    const frame = await box(page, 'xvp-player')
    assert.ok(frame.height < height - (await below(page)), 'portrait file fits ' + width)
    const available = await fits(page, 'portrait file at ' + width)
    if (width < height) assert.equal(frame.width, available)
  }
  await page.setViewportSize({ width: 1024, height: 880 })
  const chooser = page.waitForEvent('filechooser')
  await page.getByRole('button', { name: 'Open your own video' }).click()
  await (await chooser).setFiles(file('broken.mp4', Buffer.from('invalid media')))
  // The same file would fail again, so the player offers to choose another one.
  const another = page.waitForEvent('filechooser')
  await page.getByRole('button', { name: 'Choose another video' }).click()
  assert.ok(await page.locator('#open-mp4').isHidden())
  await (await another).setFiles(file('second.mp4', buffer))
  await moving(4)
  // Several files are a list.
  await drop('private-test-one', 'private-test-two')
  await moving(4)
  assert.equal(await chosen(page, 'Playlist'), '1 of 2')
  await page.locator('#next').click()
  await page.locator('#heading').getByText('private-test-two').waitFor()
  // Open the multi-track fixture as a File while HTTP requests for it remain blocked.
  await input.setInputFiles('dist/night-signal.mp4')
  await moving()
  await toggle(page)
  await choose(page, 'Sound', 'Sea and signals')
  await choose(page, 'Subtitles', 'English')
  await ask(page, (node) => (node.currentTime = 5))
  await cue(page, 'Mum whistled')
  await page.getByRole('button', { name: 'Back to the sample' }).click()
  await becomes(page, 'idle')
  assert.ok(await page.locator('xvp-player picture').isVisible())
  assert.equal(await at(page), 0)
  assert.equal(await page.locator('#first-picture').textContent(), invitation)
  assert.deepEqual(unexpected, [])
  await page.context().unrouteAll()
  await page.locator('#start').click()
  await past(page, 0.1)
  assert.ok((await at(page)) < 2)
  assert.equal(await page.locator('#heading').textContent(), 'Sample video')
  assert.ok(
    Math.abs(await ask(page, (node) => node.clientWidth / node.clientHeight - 16 / 9)) < 0.01,
  )
})

test('a phone taps the picture for controls, skips by double tap and can fill the window', async (t) => {
  const page = await open(t, phone)
  // An iPhone has no fullscreen for page elements.
  await page.addInitScript(() =>
    Object.defineProperty(Document.prototype, 'fullscreenEnabled', { get: () => false }),
  )
  await page.goto(origin)
  await page.locator('#start').tap()
  await past(page, 0.3)
  const surface = page.locator('#surface')
  const { width, height } = await box(page, 'xvp-player')
  const right = { position: { x: width * 0.9, y: height * 0.65 } }
  await surface.tap(right)
  await surface.tap(right)
  await past(page, 10)
  assert.equal(await page.locator('#bump').textContent(), '10 s')
  await page.locator('#stage.idle').waitFor()
  await surface.tap({ position: { x: width / 2, y: height * 0.25 } })
  await page.locator('#stage.shown').waitFor()
  await page.locator('#full').tap()
  await page.locator('#stage.filled').waitFor()
  // The filled window covers the page and its sticky header.
  assert.deepEqual(await box(page, '#stage'), { x: 0, y: 0, ...phone.viewport })
  const covered = await page.evaluate(() =>
    [20, innerHeight / 2, innerHeight - 20].every((y) =>
      document.elementFromPoint(innerWidth / 2, y).matches('xvp-player'),
    ),
  )
  assert.ok(covered)
  await page.keyboard.press('Escape')
  await page.locator('#stage:not(.filled)').waitFor()
})

test('touch scrubbing previews a chapter and commits the seek on release', async (t) => {
  const page = await open(t, phone)
  await page.goto(origin)
  await page.locator('#start').tap()
  await past(page, 0.2)
  await page.locator('#play').tap()
  await becomes(page, 'paused')
  const scrolled = await page.evaluate(() => scrollY)
  const rail = await box(page, '#timeline')
  const session = await page.context().newCDPSession(page)
  const y = rail.y + rail.height / 2
  const touch = (type, ...points) => {
    const touchPoints = points.map((part) => ({ x: rail.x + rail.width * part, y }))
    return session.send('Input.dispatchTouchEvent', { type, touchPoints })
  }
  await touch('touchStart', 0.15)
  await touch('touchMove', 0.4)
  await touch('touchMove', 0.67)
  const preview = page.locator('#peek')
  await preview.locator('canvas:visible').waitFor()
  assert.ok(await preview.locator('span').textContent())
  const stamp = await preview.locator('b').textContent()
  const stage = await box(page, 'xvp-player')
  const bubble = await preview.boundingBox()
  assert.ok(bubble.y >= stage.y && bubble.y + bubble.height <= y)
  await touch('touchEnd')
  await preview.waitFor({ state: 'hidden' })
  assert.equal(await page.evaluate(() => scrollY), scrolled)
  assert.equal(await page.locator('#current').textContent(), stamp)
  assert.ok(Math.abs((await at(page)) - 40) < 1)
})

test('the picture fills an upright phone and fits beside the words on its side', async (t) => {
  const page = await open(t, phone)
  await page.goto(origin)
  await page.locator('#start').tap()
  await past(page, 0.1)
  for (const width of [320, 375, 430, 650, 768, 820]) {
    await page.setViewportSize({ width, height: 1024 })
    await fits(page, String(width))
    const frame = await box(page, 'xvp-player')
    assert.ok(Math.abs(frame.x) < 0.1 && Math.abs(frame.width - width) < 0.1, String(width))
  }
  for (const [width, height] of [
    [568, 320],
    [667, 375],
    [844, 390],
    [932, 430],
  ]) {
    await page.setViewportSize({ width, height })
    await fits(page, String(width))
    await page.locator('#player').evaluate((node) => node.scrollIntoView())
    const frame = await box(page, 'xvp-player')
    const words = await box(page, '.file-tools')
    assert.ok(frame.x >= words.x + words.width, String(width))
    assert.ok(frame.y >= (await below(page)) && frame.y + frame.height <= height, String(width))
  }
  // Turning the phone does not stop the video.
  const before = await at(page)
  await page.setViewportSize({ width: 390, height: 844 })
  await past(page, before + 0.5)
  await becomes(page, 'playing')
})

test('a browser that is too old for the player gets the picture and the file', async (t) => {
  const page = await open(t, { viewport: { width: 1280, height: 900 } })
  // The oldest browsers that the player runs in are the first with popovers.
  await page.addInitScript(() => delete HTMLElement.prototype.popover)
  const requests = heavy(page)
  await page.goto(origin)
  const link = page.getByRole('link', { name: 'Open the MP4' })
  await link.waitFor()
  assert.match(await page.locator('#first-picture').textContent(), /could not start/)
  assert.ok(await page.locator('xvp-player picture').isVisible())
  assert.equal(await page.getByRole('button', { name: 'Open your own video' }).count(), 0)
  assert.equal((await page.request.head(local + (await link.getAttribute('href')))).status(), 200)
  assert.deepEqual(requests, [])
})

test('the poster is the opening picture of every sample size', async (t) => {
  const page = await open(t)
  await page.goto(origin)
  const poster = await page.locator('xvp-player picture img').getAttribute('src')
  const pictures = await posters(page)
  await page.goto(origin + 'platforms/web/')
  assert.deepEqual(await posters(page), pictures)
  // Compare decoded pixels, allowing for scaling and compression.
  const pixels = (file) =>
    ffmpeg(`-v error -i ${file} -frames:v 1 -vf scale=160:90`, '-pix_fmt rgb24 -f rawvideo -')
  const still = pixels('src' + poster)
  const samples = readdirSync('dist').filter((file) => /^night-signal.*\.mp4$/.test(file))
  assert.equal(samples.length, 4)
  const files = [...pictures].map((path) => 'src' + path)
  files.push(...samples.map((name) => 'dist/' + name))
  for (const file of files) {
    const frame = pixels(file)
    const error = frame.reduce((sum, value, i) => sum + Math.abs(value - still[i]), 0)
    assert.ok(error / still.length < 5, file + ' differs from the poster')
  }
})

test('the home page quotes the results of the benchmark page and leads to them', async (t) => {
  const page = await open(t, { viewport: { width: 1280, height: 900 }, reducedMotion: 'reduce' })
  /** Names and values in a chart, without the range of the runs behind a value. */
  const bars = (chart) =>
    chart.locator('ol li').evaluateAll((items) => {
      const word = (part) => part.firstChild.textContent.replaceAll('\u00a0', ' ')
      return items.map((item) => [...item.querySelectorAll('.name, .value')].map(word))
    })
  await page.goto(origin)
  const races = []
  for (const race of await page.locator('.result').all())
    races.push([await texts(race, 'figcaption > *'), await bars(race)])
  const played = []
  for (const place of await page.locator('.formats > div').all())
    played.push(await texts(place, 'b'))
  const behind = await page.locator('.details').textContent()
  const lab = await texts(page, '.band .stats dd')
  await page.getByRole('link', { name: 'See every file' }).click()
  await page.waitForURL(origin + 'benchmarks/#formats-title')
  const title = await box(page, '#formats-title')
  assert.ok(title.y >= (await below(page)) && title.y + title.height < 900)

  assert.equal(races.length, 3)
  for (const [index, id] of ['web', 'web-hls', 'web-dash'].entries()) {
    const [[, times, against], rows] = races[index]
    const chart = page.locator('#bench-' + id)
    const [outcome] = await texts(chart, '.outcome p')
    if (times === 'Level') assert.ok(outcome.includes(`level ${against} at `), id)
    else {
      assert.ok(outcome.startsWith(times), id)
      assert.ok(outcome.includes(against.replace(/^faster than/, '') + ', the best'), id)
    }
    assert.deepEqual(rows, await bars(chart), id)
  }
  const places = []
  for (const place of await page.locator('.place').all()) {
    // Our second row is XVP without FFmpeg, and no other player.
    const rows = await texts(place, 'strong')
    const own = await place.getByText('without FFmpeg').count()
    const [ours, ...others] = own ? rows.toSpliced(1, 1) : rows
    places.push([ours, others.toSorted((a, b) => parseInt(b) - parseInt(a))[0]])
  }
  assert.deepEqual(played, places)
  // What is worse than elsewhere is on the home page too, with the same numbers.
  const lost = [
    ...(await bars(page.locator('#size-web'))),
    ...(await bars(page.locator('#memory-apple'))),
  ]
  const losses = lost.filter(([name]) => /^(XVP|Shaka Player|Video\.js|AVPlayer)$/.test(name))
  assert.equal(losses.length, 5)
  for (const [name, value] of losses) assert.ok(behind.includes(value), name + ': ' + value)
  const proofs = (await texts(page, '.proofs > li > strong')).join().replaceAll('\u00a0', ' ')
  assert.ok(proofs.startsWith(lab.slice(0, 3).join()), proofs)
})

test('the SDK part shows one platform at a time, and every one without scripts', async (t) => {
  const page = await open(t, { ...phone, reducedMotion: 'reduce' })
  await page.goto(origin)
  const part = page.locator('.sdk')
  const panel = part.getByRole('tabpanel')
  const shows = async (id, name) => {
    assert.equal(await part.getByRole('tab', { name }).getAttribute('aria-selected'), 'true')
    assert.equal(await panel.count(), 1)
    assert.equal(await panel.locator('code').first().textContent(), latest.sdks[id].install)
    assert.equal(await panel.locator('.go').getAttribute('href'), `/docs/${id}/`)
    await fits(page, id)
  }
  await shows('web', 'Web')
  await part.getByRole('tab', { name: 'Android' }).tap()
  await shows('android', 'Android')
  await page.keyboard.press('ArrowLeft')
  await shows('apple', 'Apple')
  await page.keyboard.press('Home')
  await shows('web', 'Web')
  const plain = await page.another({ javaScriptEnabled: false })
  await plain.goto(origin)
  assert.equal(await plain.locator('.sdk [role=tabpanel]:visible').count(), 3)
  assert.ok(await plain.locator('.sdk [role=tablist]').isHidden())
  assert.ok(await plain.getByRole('link', { name: 'Open the sample video' }).isVisible())
})

test('a bar fills in the time that it shows, and is complete without motion', async (t) => {
  const page = await open(t, { viewport: { width: 1280, height: 900 } })
  await page.goto(origin)
  const chart = page.locator('.results')
  const again = page.getByRole('button', { name: 'Run it again' })
  const shown = (all) => [...new Set(all.map((one) => getComputedStyle(one).opacity))].join()
  const values = '.results .value'
  assert.equal(await page.locator(values).evaluateAll(shown), '0')
  await again.scrollIntoViewIfNeeded()
  await page.waitForFunction(() => document.querySelectorAll('.results .running').length === 3)
  const race = () =>
    chart.locator('li').evaluateAll((items) =>
      Promise.all(
        items.map(async (item) => {
          const [fill] = item.querySelector('.bar i').getAnimations()
          const { duration } = fill.effect.getTiming()
          await Promise.all(item.getAnimations({ subtree: true }).map((one) => one.finished))
          return [item.querySelector('.value').textContent, duration, fill.currentTime]
        }),
      ),
    )
  const first = await race()
  assert.ok(first.length >= 10)
  for (const [text, duration, took] of first) {
    const time = parseFloat(text) * (text.endsWith('ms') ? 1 : 1000)
    assert.ok(Math.abs(duration - time) <= 5, `${text} takes ${duration} ms`)
    assert.equal(took, duration)
  }
  assert.equal(await page.locator(values).evaluateAll(shown), '1')
  await again.click()
  assert.deepEqual(await race(), first)
  const still = await page.another({ reducedMotion: 'reduce' })
  await still.goto(origin)
  assert.equal(await still.locator(values).evaluateAll(shown), '1')
  assert.ok(await still.locator('.race-key').isHidden())
})

test('error pages offer working recovery links', async (t) => {
  const page = await open(t, { viewport: { width: 320, height: 800 } })
  await page.goto(origin + '500/')
  const retry = page.waitForResponse(origin + '500/')
  await page.getByRole('link', { name: 'Try again' }).click()
  assert.equal((await retry).status(), 500)
  for (const path of ['500/', 'unknown-page/']) {
    await page.goto(origin + path)
    await page.locator('.error-actions').getByRole('link', { name: /home/i }).click()
    await page.waitForURL(origin)
  }
})

test('platforms show requirements and link to the right player, guide and results without scripts', async (t) => {
  const page = await open(t, { javaScriptEnabled: false })
  await page.goto(origin + 'platforms/')
  const ids = ['web', 'macos', 'ios', 'tvos', 'android', 'windows', 'linux']
  const rows = page.locator('.lineup tbody tr')
  const mac = page.locator('.lineup #macos .button')
  assert.equal(await mac.count(), 1)
  assert.equal(await mac.textContent(), 'Download for Mac')
  assert.equal(await mac.getAttribute('href'), latest.players.macos.url)
  for (const width of [320, 390, 650, 768, 940, 1031, 1280]) {
    await page.setViewportSize({ width, height: 820 })
    await fits(page, String(width))
    // Every fact has its own place and room. The arrow of a link turns 2px past its box.
    const crowded = await page
      .locator('.lineup tbody tr, .compare tbody tr')
      .evaluateAll((list) => {
        const meet = (a, b) =>
          Math.min(a.right, b.right) - Math.max(a.left, b.left) > 1 &&
          Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > 1
        const full = ({ cells }) => {
          const boxes = [...cells].map((cell) => cell.getBoundingClientRect())
          return (
            boxes.some((a, i) => boxes.some((b, j) => j > i && meet(a, b))) ||
            [...cells].some((cell) => cell.scrollWidth > cell.clientWidth + 3)
          )
        }
        return list.filter(full).map((row) => row.textContent.trim().slice(0, 40))
      })
    assert.deepEqual(crowded, [], String(width))
  }
  // Each platform page leads with the way to get that player.
  for (const [index, id] of ids.entries()) {
    const player = latest.players[id]
    const { url } = player ?? latest.players.web
    const act = rows.nth(index).locator('.act')
    assert.equal(await act.locator('a').getAttribute('href'), url)
    await rows.nth(index).locator('th a').click()
    await page.waitForURL(origin + 'platforms/' + id + '/')
    const action = page.locator('.page-top .button')
    if (['ios', 'tvos', 'android'].includes(id)) {
      await offers(
        action,
        { url: `https://github.com/xvpfoundation/xvp/blob/main/apps/${id}/README.md#run-it` },
        id,
      )
      await offers(page.locator('#use').getByRole('link', { name: 'View releases' }), { url }, id)
    } else await offers(action, { url }, id)
    const sdk = page.locator('.page-top .button + .go')
    assert.equal(await sdk.count(), 1, id)
    assert.equal(await sdk.textContent(), player ? 'Get the SDK' : 'Get the Web SDK')
    assert.equal(await sdk.getAttribute('href'), player ? '#start' : '/platforms/web/#start')
    const measured = page.locator('#measured')
    const speed = page.locator('main a[href^="/benchmarks/#bench-"]')
    if (player) {
      assert.equal(await page.locator('main a[href="#start"]').count(), 1)
      await sdk.click()
      const start = await box(page, '#start-title')
      assert.ok(start.y >= 0 && start.y < page.viewportSize().height, id)
      assert.equal(await page.locator('.areas li').count(), 10)
      const guide = { web: 'web', android: 'android' }[id] ?? 'apple'
      for (const link of [
        `.go[href="/platforms/features/?platform=${id}"]`,
        `.go[href="/platforms/roadmap/?platform=${id}"]`,
        `#start a[href="/docs/${guide}/"]`,
      ])
        assert.equal(await page.locator('main ' + link).count(), 1, link)
    } else assert.equal(await measured.count(), 0)
    // A platform without speed results says so, and shows no chart of them. Its
    // format result ran in a simulator, and the page says that too.
    if (['ios', 'tvos'].includes(id)) {
      assert.match(await measured.textContent(), /We have not measured speed on an /)
      assert.match(await measured.textContent(), / simulator/)
      assert.equal(await speed.or(page.locator('.bars')).count(), 0)
      assert.equal(await measured.locator('a[href="/benchmarks/#formats-title"]').count(), 1)
    } else if (id === 'android') {
      // Nobody has compared the speed of the new SDK yet, and no phone was in any test.
      assert.match(await measured.textContent(), / emulator/)
      assert.equal(await speed.or(measured.locator('.bars')).count(), 0)
      assert.equal(await measured.locator('a[href^="/benchmarks/"]').count(), 1)
    } else if (player) assert.ok((await measured.locator('.bars').count()) >= 2, id)
    await page.goto(origin + 'platforms/')
  }
  await page.setViewportSize({ width: 320, height: 740 })
  await page.getByRole('link', { name: 'See the benchmarks' }).click()
  await page.waitForURL(origin + 'benchmarks/')
  const table = page.locator('#playback-table')
  assert.equal(await table.locator('thead th:visible').count(), 7)
  assert.ok(await table.evaluate(({ parentElement: el }) => el.scrollWidth > el.clientWidth))
  await fits(page)
})

test('section backgrounds follow the page appearance outside the player', async (t) => {
  const page = await open(t, { colorScheme: 'light', reducedMotion: 'reduce' })
  for (const path of ['', 'about/', 'benchmarks/', 'platforms/web/', 'platforms/macos/']) {
    await page.goto(origin + path)
    const band = page.locator('.band')
    const colors = () =>
      band.evaluate((el) => {
        const { backgroundColor, color } = getComputedStyle(el)
        const rgb = (paint) => paint.match(/\d+/g).slice(0, 3).map(Number)
        return [rgb(backgroundColor), rgb(color)]
      })
    const [paper, ink] = await colors()
    assert.ok(paper.every((channel) => channel >= 230) && paper[0] > paper[2], path)
    if (!path) {
      const label = band.getByText('Gone', { exact: true })
      assert.equal(
        await label.evaluate((el) => getComputedStyle(el).backgroundColor),
        await band.evaluate((el) => getComputedStyle(el).backgroundColor),
      )
    }
    assert.ok(
      ink.every((channel) => channel < 60),
      path,
    )
    await page.emulateMedia({ colorScheme: 'dark' })
    const [night, text] = await colors()
    assert.ok(
      night.every((channel) => channel < 60),
      path,
    )
    assert.ok(
      text.every((channel) => channel >= 230),
      path,
    )
    await page.emulateMedia({ colorScheme: 'light' })
  }
})

test('the web player shows local playback before the SDK on phones and laptops', async (t) => {
  const page = await open(t)
  await page.goto(origin + 'platforms/web/')
  const intro = page.locator('.page-top')
  assert.match(await intro.textContent(), /nothing to install/i)
  assert.equal(await intro.locator('.button').getAttribute('href'), latest.players.web.url)
  assert.ok((await texts(page, '#keys .visually-hidden')).includes('Question mark'))
  const sections = await page.locator('main section').evaluateAll((all) => all.map((s) => s.id))
  for (const id of ['open', 'extensions', 'panel', 'touch', 'keys', 'accessibility']) {
    assert.ok(sections.includes(id) && sections.indexOf(id) < sections.indexOf('use'), id)
  }
  const hero = page.locator('.web-hero img')
  await page.evaluate(() => document.fonts.ready)
  await hero.evaluate((image) => image.decode())
  for (const [width, height] of [
    [1280, 720],
    [1440, 900],
    [390, 844],
    [320, 740],
  ]) {
    await page.setViewportSize({ width, height })
    await fits(page, String(width))
    const image = await hero.boundingBox()
    assert.ok(image.width > 0 && image.y + image.height <= height, String(width))
    assert.ok(Math.abs(image.width / image.height - 16 / 9) < 0.01)
    const display = await box(page, '.web-touch img')
    assert.ok(Math.abs(display.width / display.height - 844 / 390) < 0.01)
    const tabs = page.getByRole('tab')
    assert.equal(await tabs.count(), 4)
    for (const name of ['Playlist', 'Subtitles', 'Chapters', 'Speed']) {
      await page.getByRole('tab', { name }).click()
      const panel = page.getByRole('tabpanel', { name })
      const src = await panel.locator('img').evaluate(async (img) => {
        await img.decode()
        return new URL(img.currentSrc).pathname
      })
      assert.ok(src.startsWith('/web/' + name.toLowerCase() + '-'))
      assert.equal(src.endsWith('-720.avif'), width < 768)
    }
  }
})

test('the browser keeps room for the web address with large text', async (t) => {
  const page = await open(t, phone)
  await page.goto(origin + 'platforms/web/')
  await page.addStyleTag({ content: 'html {font-size:200%}' })
  await page.evaluate(() => document.fonts.ready)
  const clear = await page.locator('.browser-window > div').evaluate((bar) => {
    const dots = getComputedStyle(bar, '::before')
    const last = parseFloat(dots.boxShadow.split(') ').at(-1))
    const edge = parseFloat(dots.left) + last + parseFloat(dots.width)
    return bar.querySelector('span').offsetLeft - edge
  })
  assert.ok(clear > 0, String(clear))
})

test('the web and Mac players keep a readable size in short windows', async (t) => {
  const page = await open(t, { viewport: { width: 820, height: 512 } })
  for (const id of ['macos', 'web']) {
    await page.goto(origin + 'platforms/' + id + '/')
    await page.evaluate(() => document.fonts.ready)
    const image = await box(page, '.app-overview img')
    assert.ok(image.width >= 320, id)
    assert.ok(Math.abs(image.width / image.height - 16 / 9) < 0.01)
  }
})

test('the web file drop opens a video and stays still with reduced motion', async (t) => {
  const page = await open(t, { reducedMotion: 'no-preference' })
  await page.goto(origin + 'platforms/web/')
  const scene = page.locator('.web-drop')
  const playback = scene.locator('img[src*="/web/opened-"]')
  assert.equal(await playback.count(), 1)
  const frame = (alignment) =>
    scene.evaluate(async (element, block) => {
      element.scrollIntoView({ block, behavior: 'instant' })
      await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)))
      return getComputedStyle(element.querySelector('picture:last-of-type')).opacity
    }, alignment)
  for (const viewport of [phone.viewport, { width: 1440, height: 900 }]) {
    await page.setViewportSize(viewport)
    assert.equal(await frame('center'), '1')
    await playback.evaluate((img) => img.decode())
    assert.equal(await frame('end'), '0')
  }
  await page.emulateMedia({ reducedMotion: 'reduce' })
  assert.ok(await playback.isHidden())
  assert.ok(await scene.locator('img').first().isVisible())
  assert.equal(await scene.evaluate((el) => el.getAnimations({ subtree: true }).length), 0)
})

test('the web page runs the code that it shows, and the Mac page lights the key that is down', async (t) => {
  const page = await open(t, { viewport: { width: 1280, height: 900 } })
  await page.goto(origin + 'platforms/web/')
  const run = page.locator('#run')
  const result = page.locator('#run-result')
  const lines = await page.locator('#use pre code').textContent()
  assert.match(lines, /createPlayer\(stage\)[^]+open\('\/[\w-]+\.mp4'\)[^]+play\(\)/)
  // A browser that cannot do it says so, and the button works again.
  await page.route('**/*.mp4', (route) => route.abort())
  await run.click()
  await result.getByText('This browser could not run it.').waitFor()
  await page.unroute('**/*.mp4')
  await run.click()
  await result.getByText(/^First picture after \d+ ms, over your connection\.$/).waitFor()
  await page.waitForFunction(() => document.querySelector('#run').textContent === 'Pause')
  const picture = await box(page, '#stage canvas')
  assert.ok(picture.width > 300)
  assert.ok(await page.locator('.run-stage #stage.on').isVisible())
  await run.click()
  await page.waitForFunction(() => document.querySelector('#run').textContent === 'Play')

  await page.goto(origin + 'platforms/macos/')
  const down = page.locator('.keys kbd.down')
  for (const [key, cap] of Object.entries({ ArrowLeft: '←', f: 'F' })) {
    await page.keyboard.down(key)
    assert.deepEqual(await down.allTextContents(), [cap])
    await page.keyboard.up(key)
    assert.equal(await down.count(), 0)
  }
})

test('the Mac shortcuts distinguish single letters from menu commands', async (t) => {
  const page = await open(t)
  await page.goto(origin + 'platforms/macos/#use')
  const down = page.locator('.keys kbd.down')
  for (const [key, labels] of [
    ['l', ['L']],
    ['o', []],
    ['ArrowUp', ['↑']],
    ['Control+f', []],
    ['Space', ['Space']],
  ]) {
    const keys = key.split('+')
    for (const part of keys) await page.keyboard.down(part)
    assert.deepEqual(await down.allTextContents(), labels, key)
    for (const part of keys.reverse()) await page.keyboard.up(part)
    assert.equal(await down.count(), 0)
  }
})

test('the Mac install button copies the Homebrew command on its own', async (t) => {
  const page = await open(t, phone)
  await page.goto(origin + 'platforms/macos/#install')
  const copy = page.locator('#install .copy')
  assert.equal(await copy.count(), 1)
  await page.evaluate(() => {
    const writeText = async (text) => (window.copied = text)
    Object.defineProperty(navigator, 'clipboard', { value: { writeText } })
  })
  await copy.press('Enter')
  assert.equal(await page.evaluate(() => window.copied), latest.players.macos.brew)
  assert.equal(await copy.textContent(), 'Copied')
  await page.evaluate(() => {
    navigator.clipboard.writeText = () => Promise.reject(new Error('blocked'))
  })
  await copy.tap()
  assert.equal(await page.evaluate(() => getSelection().toString()), latest.players.macos.brew)
})

test('the TV sits on the same background as the rest of the page', async (t) => {
  const page = await open(t)
  await page.goto(origin + 'platforms/tvos/')
  for (const colorScheme of ['light', 'dark']) {
    await page.emulateMedia({ colorScheme })
    const backgrounds = await page
      .locator('.page-top, .theater')
      .evaluateAll((parts) => parts.map((part) => getComputedStyle(part).backgroundColor))
    assert.equal(backgrounds.length, 2)
    assert.equal(backgrounds[0], backgrounds[1], colorScheme)
  }
})

test('platforms have two even rows of full-height links on phones', async (t) => {
  const page = await open(t, phone)
  await page.goto(origin + 'platforms/web/')
  await page.evaluate(() => document.fonts.ready)
  for (const width of [320, 390, 430, 480, 530]) {
    await page.setViewportSize({ width, height: 800 })
    if (width === 530) await page.addStyleTag({ content: '.switch a {letter-spacing:.12em}' })
    const links = await page
      .locator('.switch a')
      .evaluateAll((items) => items.map((item) => item.getBoundingClientRect().toJSON()))
    const rows = Object.values(Object.groupBy(links, (link) => link.y))
    assert.deepEqual(
      rows.map((row) => row.length),
      [4, 4],
      String(width),
    )
    assert.ok(links.every((link) => link.height >= 44))
    assert.ok((await box(page, '.page-top .go')).height >= 44)
    await fits(page)
  }
})

test('the Foundation story follows the introduction with one section gap', async (t) => {
  const page = await open(t)
  await page.goto(origin + 'about/')
  for (const width of [390, 1280]) {
    await page.setViewportSize({ width, height: 850 })
    const intro = await box(page, '.page-top')
    assert.equal((await box(page, '#why-title')).y, intro.y + intro.height)
  }
})

test('the time on the missing page fits its track on wide screens and with extra spacing', async (t) => {
  const page = await open(t, { viewport: { width: 1920, height: 1080 } })
  await page.goto(origin + 'missing-page/')
  await page.evaluate(() => document.fonts.ready)
  const fitsTrack = () => page.locator('.past p').evaluate((p) => p.scrollWidth <= p.clientWidth)
  assert.ok(await fitsTrack())
  await page.addStyleTag({ content: '.past * {letter-spacing:.12em;word-spacing:.16em}' })
  for (const width of [320, 390, 1920]) {
    await page.setViewportSize({ width, height: 800 })
    assert.ok(await fitsTrack(), String(width))
  }
})

test('switching platforms keeps the links, title and main action in place', async (t) => {
  const page = await open(t)
  const positions = async (id) => {
    await page.goto(origin + 'platforms/' + id + '/')
    await page.evaluate(() => document.fonts.ready)
    return page.locator('.switch a, h1, .page-top .button').evaluateAll((items) =>
      items.map((item) => {
        const { x, y, height } = item.getBoundingClientRect()
        return [x, y, height]
      }),
    )
  }
  for (const width of [320, 390, 960, 1024, 1280, 1512]) {
    await page.setViewportSize({ width, height: 800 })
    const web = await positions('web')
    for (const id of ['macos', 'ios', 'tvos', 'android', 'windows', 'linux'])
      assert.deepEqual(await positions(id), web, `${id} at ${width}`)
  }
})

test('the Mac platform switcher, download and whole player fit on laptop screens', async (t) => {
  const page = await open(t, { viewport: { width: 1280, height: 720 } })
  await page.goto(origin + 'platforms/macos/')
  const platforms = page.getByRole('navigation', { name: 'Platforms', exact: true })
  assert.equal(await platforms.locator('[aria-current="page"]').textContent(), 'macOS')
  assert.equal(await page.locator('.page-top .button').count(), 1)
  const link = page.getByRole('link', { name: 'Download for Mac', exact: true })
  assert.equal(await link.getAttribute('href'), latest.players.macos.url)
  await page.evaluate(() => document.fonts.ready)
  const picture = page.locator('.mac-hero img')
  await picture.evaluate((image) => image.decode())
  for (const [width, height] of [
    [820, 730],
    [1280, 600],
    [1280, 720],
    [1366, 768],
    [1440, 900],
  ]) {
    await page.setViewportSize({ width, height })
    const nav = await platforms.boundingBox()
    const title = await box(page, 'h1')
    assert.ok(nav.y >= (await below(page)) && nav.y + nav.height <= title.y, `${width} × ${height}`)
    const requirements = await box(page, '.page-top p')
    const download = await link.boundingBox()
    assert.equal(requirements.x, download.x)
    assert.ok(requirements.y + requirements.height < download.y)
    for (const element of [link, picture]) {
      const bounds = await element.boundingBox()
      assert.ok(
        bounds && bounds.y >= 0 && bounds.y + bounds.height <= height,
        `${width} × ${height}`,
      )
    }
  }
})

test('the Mac Welcome window sits beside the copy on wide screens and below it on phones', async (t) => {
  const page = await open(t)
  await page.goto(origin + 'platforms/macos/#windows')
  for (const colorScheme of ['light', 'dark']) {
    await page.emulateMedia({ colorScheme })
    for (const width of [1280, 390]) {
      await page.setViewportSize({ width, height: 850 })
      const words = await box(page, '#windows .chapter-head')
      const welcome = await box(page, '#windows img')
      if (width > 1000) {
        assert.ok(welcome.x > words.x + words.width && welcome.width > words.width)
        assert.ok(Math.abs(welcome.y + welcome.height / 2 - words.y - words.height / 2) < 1)
      } else {
        assert.ok(welcome.y > words.y + words.height && welcome.x === words.x)
      }
    }
  }
})

test('the Mac Mini Player leaves the timeline visible at every size', async (t) => {
  const page = await open(t, { reducedMotion: 'reduce' })
  await page.goto(origin + 'platforms/macos/#music')
  for (const width of [320, 390, 767, 768, 960, 1280, 1920]) {
    await page.setViewportSize({ width, height: 844 })
    for (const image of await page.locator('#timeline img, #music img, #finder img').all()) {
      await image.scrollIntoViewIfNeeded()
      await image.evaluate((img) => img.decode())
    }
    const main = await box(page, '#music img[src^="/macos/music-"]')
    const mini = await box(page, '#music img[src^="/macos/mini-"]')
    const overlap = main.y + main.height - mini.y
    assert.ok(overlap > 0 && overlap < main.height * 0.04, String(width))
    assert.ok(mini.x + mini.width > main.x + main.width, String(width))
    await fits(page, String(width))
  }
})

test('the Mac page floats Picture in Picture over the main window', async (t) => {
  const page = await open(t)
  await page.goto(origin + 'platforms/macos/#pip')
  for (const width of [1280, 390]) {
    await page.setViewportSize({ width, height: 850 })
    const main = await box(page, '#pip img[src^="/macos/inline-"]')
    const pip = await box(page, '#pip img[src^="/macos/pip-"]')
    assert.ok(pip.y > main.y && pip.y < main.y + main.height)
    assert.ok(pip.width <= main.width / 2 && pip.x + pip.width > main.x + main.width)
    assert.ok(pip.y + pip.height > main.y + main.height)
    assert.ok(pip.x + pip.width <= width)
  }
})

test('the Mac speedometer settles after one sweep and keeps the times in the charts', async (t) => {
  const page = await open(t, { reducedMotion: 'no-preference' })
  await page.goto(origin + 'platforms/macos/')
  const dial = page.locator('.mac-dial')
  assert.equal((await dial.locator('figcaption').textContent()).trim(), 'Fast from the start')
  const charts = page.locator('#measured .charts figure')
  assert.equal(await charts.count(), 4)
  for (const chart of [charts.first(), charts.nth(1)])
    assert.match(await chart.textContent(), /XVP.*ms.*AVPlayer.*ms/s)
  const needle = dial.locator('.needle')
  const reachesPivot = await needle.evaluate((el) => {
    const bounds = el.querySelector('path').getBBox()
    const pivot = parseFloat(getComputedStyle(el).transformOrigin.split(' ')[1])
    return bounds.y < pivot && bounds.y + bounds.height > pivot
  })
  assert.ok(reachesPivot)
  const angle = () => needle.evaluate((el) => getComputedStyle(el).transform)
  const initial = await angle()
  await dial.scrollIntoViewIfNeeded()
  await page.waitForFunction(() => document.querySelector('.mac-dial.running'))
  await needle.evaluate((el) => Promise.all(el.getAnimations().map((a) => a.finished)))
  const final = await angle()
  assert.notEqual(final, initial)
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await page.reload()
  assert.equal(await angle(), final)
  assert.equal(await needle.evaluate((el) => el.getAnimations().length), 0)
})

test('the Mac page moves its windows only when motion is welcome', async (t) => {
  const page = await open(t, { reducedMotion: 'no-preference' })
  await page.goto(origin + 'platforms/macos/')
  const moving = () =>
    page
      .locator('#windows, #open, #timeline')
      .evaluateAll((scenes) =>
        scenes.map((scene) => scene.getAnimations({ subtree: true }).length > 0),
      )
  assert.deepEqual(await moving(), [true, true, true])
  const picture = page.locator('.mac-pip .app-window').last()
  const position = (alignment) =>
    picture.evaluate(async (element, block) => {
      element.parentElement.scrollIntoView({ block, behavior: 'instant' })
      await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)))
      const main = element.parentElement.getBoundingClientRect()
      const frame = element.getBoundingClientRect()
      return [frame.left - main.left, frame.width].map(Math.round)
    }, alignment)
  const [left, width] = await position('end')
  const corner = await position('center')
  assert.ok(corner[0] > left && corner[1] < width)
  await page.emulateMedia({ reducedMotion: 'reduce' })
  assert.deepEqual(await moving(), [false, false, false])
  assert.deepEqual(await position('end'), corner)
  assert.deepEqual(await position('center'), corner)
})

test('the Mac panel stays put as its tabs change', async (t) => {
  const page = await open(t, { reducedMotion: 'reduce' })
  await page.goto(origin + 'platforms/macos/')
  await page.evaluate(() => document.fonts.ready)
  const tour = page.locator('.tour')
  for (const width of [320, 390, 768, 1280]) {
    await page.setViewportSize({ width, height: 844 })
    const frames = []
    for (const tab of await tour.getByRole('tab').all()) {
      await tab.click()
      const image = await tour.getByRole('tabpanel').locator('img').boundingBox()
      const top = (await tour.boundingBox()).y
      frames.push([Math.round(image.y - top), Math.round(image.height)])
    }
    for (const frame of frames) assert.deepEqual(frame, frames[0], String(width))
  }
})

test('the Mac page shows the app, one part of the panel at a time', async (t) => {
  const page = await open(t, { ...phone, reducedMotion: 'reduce' })
  const shown = (picture) =>
    picture.evaluate((image) => image.decode().then(() => new URL(image.currentSrc).pathname))
  await page.goto(origin + 'platforms/macos/')
  assert.ok(
    await page
      .locator('main img')
      .evaluateAll((images) => images.every((image) => !image.draggable)),
  )
  const first = page.locator('.app-window img').first()
  assert.equal(await first.getAttribute('fetchpriority'), 'high')
  assert.match(await shown(first), /^\/macos\/player-\d+\.avif$/)
  const tour = page.locator('.tour')
  const panels = {
    Chapters: 'chapters',
    Subtitles: 'subtitles',
    Playlist: 'playlist',
    Audio: 'sound',
    Video: 'picture',
  }
  assert.deepEqual(await tour.getByRole('tab').allTextContents(), Object.keys(panels))
  for (const [name, file] of Object.entries(panels)) {
    await tour.getByRole('tab', { name, exact: true }).tap()
    const panel = tour.getByRole('tabpanel', { name })
    assert.equal(await tour.locator('[role=tabpanel]:visible').count(), 1)
    assert.match(await shown(panel.locator('img')), new RegExp(`^/macos/${file}-`))
    await fits(page, name)
  }
  for (const name of ['inline', 'pip']) {
    const image = page.locator(`#pip img[src^="/macos/${name}-"]`)
    await image.scrollIntoViewIfNeeded()
    assert.ok((await shown(image)).startsWith('/macos/' + name + '-'))
  }
  // The other windows look like those on the visitor's Mac.
  for (const look of ['light', 'dark']) {
    await page.emulateMedia({ colorScheme: look })
    for (const name of ['address', 'welcome', 'inspector']) {
      const picture = page.locator(`img[src^="/macos/${name}-"]`)
      await picture.scrollIntoViewIfNeeded()
      await page.waitForFunction(
        ([start, part]) => document.querySelector(start).currentSrc.includes(part),
        [`img[src^="/macos/${name}-"]`, `${name}-${look}-`],
      )
      assert.match(await shown(picture), new RegExp(`${name}-${look}-`))
    }
  }
})

test('the page to get XVP offers the player for the visitor’s device', async (t) => {
  const page = await open(t, { javaScriptEnabled: false })
  await page.goto(origin + 'downloads/')
  const yours = (tab) => tab.locator('.yours [data-device]:visible')
  // Without scripts it is the player that runs anywhere.
  assert.equal(await yours(page).getAttribute('data-device'), 'web')
  const mac = 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)'
  for (const [id, userAgent, touches = 0] of [
    ['macos', mac],
    ['ios', mac, 5],
    ['ios', 'Mozilla/5.0 (iPhone; CPU iPhone OS 27_3 like Mac OS X)', 5],
    ['android', 'Mozilla/5.0 (Linux; Android 17; Pixel 10)', 5],
    ['windows', 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)'],
    ['linux', 'Mozilla/5.0 (X11; Linux x86_64)'],
  ]) {
    const other = await page.another({ userAgent, viewport: phone.viewport })
    await other.addInitScript((points) => {
      Object.defineProperty(Navigator.prototype, 'maxTouchPoints', { get: () => points })
      Object.defineProperty(Navigator.prototype, 'userAgentData', { get: () => undefined })
    }, touches)
    await other.goto(origin + 'downloads/')
    assert.equal(await yours(other).count(), 1, id)
    assert.equal(await yours(other).getAttribute('data-device'), id)
    const player = latest.players[id] ?? latest.players.web
    await offers(yours(other).locator('.button').first(), player, id)
    // The list below has every other player, and this one too for a link that leads to it.
    assert.equal(await other.locator('.players > li:visible').count(), 6, id)
    assert.ok(await other.locator('#' + id).isHidden())
    await fits(other, id)
    await other.goto(origin + 'platforms/')
    await other.goto(origin + 'downloads/#' + id)
    assert.ok(await other.locator('#' + id).isVisible())
  }
})

test('a page has the same layout with motion and without', async (t) => {
  const page = await open(t, { viewport: { width: 1280, height: 900 } })
  const still = await page.another({ viewport: page.viewportSize(), reducedMotion: 'reduce' })
  const sizes = (tab) =>
    tab.locator('.site-header a, h1, h2, h3, main dt, main dd').evaluateAll((parts) =>
      parts.map((part) => {
        const { left, width, height } = part.getBoundingClientRect()
        return [part.textContent.trim().slice(0, 40), ...[left, width, height].map(Math.round)]
      }),
    )
  for (const path of ['', 'benchmarks/', 'platforms/web/', 'platforms/macos/']) {
    for (const one of [page, still]) await one.goto(origin + path)
    const calm = await sizes(still)
    const moving = await sizes(page)
    assert.equal(moving.length, calm.length, path)
    const moved = moving.filter((part, i) => String(part) !== String(calm[i]))
    assert.deepEqual(moved, [], path)
  }
})

test('segmented controls have even edges and leave no gap', async (t) => {
  const page = await open(t, { reducedMotion: 'reduce' })
  const paths = ['', 'benchmarks/', 'platforms/features/', 'platforms/roadmap/']
  for (const path of paths) {
    await page.goto(origin + path)
    const groups = page.locator('.segments')
    assert.equal(await groups.count(), path.includes('features') ? 2 : 1)
    for (const width of [320, 390, 540, 768, 1024, 1440]) {
      await page.setViewportSize({ width, height: 900 })
      const uneven = await groups.evaluateAll((all) =>
        all.flatMap((group) => {
          const outer = group.getBoundingClientRect()
          const items = [...group.querySelectorAll('button, label')]
          const boxes = items.map((item) => item.getBoundingClientRect())
          const [first, last] = [boxes[0], boxes.at(-1)]
          const edge = first.left - outer.left
          const far = (a, b) => Math.abs(a - b) > 1
          const wrong = items.filter((item, i) => {
            const [own, before] = [boxes[i], boxes[i - 1]]
            if (item.scrollWidth > item.clientWidth + 1 || own.height < 38) return true
            if (!before) return false
            // The next one stands beside it, or starts a new line of the same kind.
            return far(own.top, before.top)
              ? far(own.left - outer.left, edge) || far(own.top, before.bottom)
              : far(own.left, before.right) || far(own.height, before.height)
          })
          if (far(outer.right - last.right, edge)) wrong.push(items.at(-1))
          if (far(outer.bottom - last.bottom, first.top - outer.top)) wrong.push(items.at(-1))
          return wrong.map((item) => item.textContent.trim())
        }),
      )
      assert.deepEqual(uneven, [], path + ' at ' + width + 'px')
    }
  }
})

test('feature and roadmap filters narrow by platform, state and text, and work from a link', async (t) => {
  const data = JSON.parse(readFileSync('features.json', 'utf8'))
  const rows = data.sections.flatMap((section) => section.rows)
  const on = (name, matches) => rows.filter((row) => matches(row[data.platforms.indexOf(name) + 1]))
  const planned = (name) => on(name, (state) => state === 'Planned').map((row) => row[0])
  // An object is a claim that nobody has checked yet.
  const partly = (state) => typeof state === 'string' && !/^(Yes|Planned)$/.test(state)
  const limited = on('Android', partly)

  // Without scripts both pages are complete and show no controls that cannot work.
  const plain = await open(t, { javaScriptEnabled: false })
  await plain.goto(origin + 'platforms/features/?platform=android')
  assert.ok(await plain.getByRole('search').isHidden())
  assert.equal(await plain.locator('.matrix tbody tr:visible').count(), rows.length)
  const head = await texts(plain, '.matrix >> nth=0 >> thead th:visible')
  assert.deepEqual(head, ['Feature', 'Web', 'macOS', 'iOS', 'tvOS', 'Android'])
  assert.ok(await plain.locator('#meanings-title').isVisible())
  // The names of the platforms stay in view above a long table.
  await plain
    .locator('.matrix tbody tr')
    .nth(8)
    .evaluate((row) => scrollBy(0, row.getBoundingClientRect().top - 200))
  const { y } = await plain.locator('.matrix thead th').nth(1).boundingBox()
  assert.ok(Math.abs(y - (await below(plain))) < 2, `the names are at ${y}`)
  await plain.goto(origin + 'platforms/roadmap/?platform=tvos')
  assert.ok(await plain.getByRole('search').isHidden())
  await plain.locator('.areas summary').first().click()
  assert.ok(await plain.locator('.areas [data-row]').first().isVisible())

  for (const width of [1280, 320]) {
    const page = await plain.another({ viewport: { width, height: 800 } })
    await page.goto(origin + 'platforms/features/')
    const form = page.getByRole('search', { name: 'Features' })
    const visible = page.locator('.matrix tbody tr:visible')
    const names = async () =>
      (await texts(visible, 'summary:visible, .plain, th:not(:has(*))')).map((name) => name.trim())
    const found = form.getByRole('status')
    const search = form.getByRole('searchbox')
    const radio = (name) => form.getByRole('radio', { name, exact: true })
    const count = async (number, text) => {
      assert.equal(await visible.count(), number)
      assert.equal(await found.textContent(), text)
    }
    const all = rows.length + ' features'
    await count(rows.length, all)

    await radio('Android').check()
    await count(rows.length, all + ' on Android')
    assert.equal(await visible.first().locator('td:visible').count(), 1)
    // Every limit of the chosen platform is on the page in words.
    const limits = page.locator('.matrix td[data-on=android][data-state=limited]')
    assert.equal(await limits.count(), limited.length)
    const reasons = await limits.locator('.why').allTextContents()
    assert.equal(reasons.length, limited.length)
    for (const reason of reasons) assert.match(reason, /^\S.+\.$/)
    await radio('Planned').check()
    const missing = planned('Android')
    await count(missing.length, missing.length + ' features still planned on Android')
    assert.equal(new URL(page.url()).search, '?platform=android&status=planned')
    await fits(page)

    // An area with no match leaves the page.
    await search.fill('airplay')
    assert.deepEqual(await names(), ['AirPlay and Google Cast controls'])
    assert.ok((await page.locator('.area:visible').count()) < data.sections.length)
    await search.fill('no such feature')
    assert.equal(await visible.count(), 0)
    assert.ok(await page.locator('.nothing').isVisible())
    await page.locator('.nothing .clear').click()
    await count(rows.length, all)
    assert.equal(new URL(page.url()).search, '')
    assert.equal(await search.evaluate((node) => node === document.activeElement), true)
    // Other names lead to a feature too, and Escape starts over.
    await search.fill('chromecast')
    assert.ok((await names()).includes('AirPlay and Google Cast controls'))
    await search.press('Escape')
    await count(rows.length, all)

    // The choices of the platforms stay in view, over the marks of their columns.
    const offsets = await page.evaluate(async () => {
      const row = document.querySelectorAll('.matrix tbody tr')[30]
      row.scrollIntoView({ block: 'center', behavior: 'instant' })
      await new Promise((done) => requestAnimationFrame(() => setTimeout(done)))
      const middle = (node) => {
        const { left, right } = node.getBoundingClientRect()
        return (left + right) / 2
      }
      const labels = [...document.querySelectorAll('.platforms label')].slice(1)
      return labels.map((label, i) => middle(label) - middle(row.cells[i + 1].firstChild))
    })
    assert.equal(offsets.length, data.platforms.length)
    assert.ok(Math.max(...offsets.map(Math.abs)) < 2, `${offsets} at ${width}`)
    const stop = (await box(page, '.platforms')).y - (await below(page))
    assert.ok(stop >= 0 && stop < 17, `the platforms stop ${stop}px below the header`)

    // A row opens to its limits, by keyboard too, and names the platforms they are for.
    const feature = visible.filter({ has: page.getByText('Picture in Picture', { exact: true }) })
    await feature.locator('summary').press('Enter')
    const why = feature.locator('dl')
    assert.ok(await why.isVisible())
    assert.match(await why.textContent(), /WebThrough the browser\./)
    await feature.locator('summary').press('Enter')
    assert.ok(await why.isHidden())
    // A search that matches only a limit opens the row that has it.
    await search.fill('browser offers it')
    assert.equal(await visible.count(), 1)
    assert.ok(await why.isVisible())
    await search.press('Escape')
    assert.ok(await why.isHidden())

    // The row right under the platforms stays there when the platform changes.
    const reading = page.locator('.matrix tbody tr').nth(40)
    await reading.evaluate((row) => {
      row.scrollIntoView({ block: 'center', behavior: 'instant' })
      const { bottom } = row.closest('[data-matrix]').querySelector('.bar').getBoundingClientRect()
      scrollBy({ top: row.getBoundingClientRect().top - bottom + 4, behavior: 'instant' })
    })
    const top = async () => (await reading.boundingBox()).y
    const before = await top()
    for (const name of ['iOS', 'Android', 'All']) {
      await press(page, `.platforms label:text-is("${name}")`)
      assert.ok(await radio(name).isChecked())
      assert.ok(Math.abs((await top()) - before) < 1, `${before} became ${await top()}`)
    }

    // Each count at the top leads to exactly those features.
    await page.goto(origin + 'platforms/features/')
    const links = page.locator('.standing a[href^="?"]')
    assert.equal(await links.count(), 4 * data.platforms.length)
    for (const link of await links.all()) {
      await link.click()
      assert.equal(await visible.count(), Number(await link.textContent()))
    }
    await page.goBack()
    assert.ok(await radio('Planned').isChecked())
    assert.ok(await radio('Android').isChecked())
    assert.equal(await visible.count(), missing.length)

    // A link from a platform page opens that platform's view, at the linked area.
    await page.goto(origin + 'platforms/features/?platform=ios#captions')
    assert.ok(await radio('iOS').isChecked())
    assert.deepEqual(await found.textContent(), all + ' on iOS')
    const heading = await box(page, '#captions h3')
    const bar = await box(page, '.platforms')
    assert.ok(heading.y >= bar.y + bar.height - 1 && heading.y < 400, 'the area is under the bar')

    await page.goto(origin + 'platforms/roadmap/?platform=tvos#gaps-title')
    const roadmap = page.getByRole('search', { name: 'Planned features' })
    const items = page.locator('.areas [data-row]:visible')
    const choice = (name) => roadmap.getByRole('radio', { name, exact: true })
    const listed = roadmap.getByRole('status')
    assert.ok(await choice('tvOS').isChecked())
    // Each platform lists what it lacks, and a search narrows that.
    for (const name of ['tvOS', ...data.platforms]) {
      await choice(name).check()
      const lacks = planned(name)
      assert.deepEqual(await texts(items, '.name'), lacks, name)
      const where = name === 'Web' ? 'the web' : name
      const features = lacks.length === 1 ? 'feature' : 'features'
      assert.equal(await listed.textContent(), `${lacks.length} ${features} planned for ${where}`)
    }
    await roadmap.getByRole('searchbox').fill('no such feature')
    assert.equal(await items.count(), 0)
    assert.ok(await page.locator('.nothing').isVisible())
    await roadmap.getByRole('searchbox').fill('')
    await choice('All').check()
    const lacking = rows.filter((row) => row.slice(1).includes('Planned'))
    assert.equal(await listed.textContent(), lacking.length + ' features planned')
    assert.equal(new URL(page.url()).search, '')
    await fits(page)
    await page.close()
  }
})

test('one field answers what plays where, and agrees with the list below it', async (t) => {
  const page = await open(t, phone)
  await page.goto(origin + 'formats/')
  const field = page.getByRole('searchbox', { name: 'File ending or format' })
  const answer = page.locator('.answer')
  const status = page.locator('.lookup [role=status]')
  assert.ok(await answer.isHidden())
  // Each way to ask for a file leads to the same answer.
  for (const query of ['.mkv', 'holiday.MKV', 'matroska']) {
    await field.fill(query)
    assert.equal(await answer.locator('h2').textContent(), '.mkv', query)
    assert.equal(new URL(page.url()).searchParams.get('q'), query)
    assert.equal(await status.textContent(), 'Matroska. Plays on all five platforms.')
  }
  await field.fill('zzz')
  assert.match(await answer.textContent(), /^We do not know “zzz”/)
  await field.fill('')
  assert.ok(await answer.isHidden())
  assert.equal(new URL(page.url()).search, '')

  // Every name gets the answer that its row in the list gives, platform by platform.
  const list = await page.locator('.catalog tbody tr').evaluateAll((rows) => {
    const input = document.querySelector('.lookup input')
    const reply = document.querySelector('.answer')
    return rows.map((row) => {
      input.value = row.querySelector('b').textContent
      input.dispatchEvent(new Event('input', { bubbles: true }))
      return {
        name: input.value,
        states: [...row.cells].slice(1, 4).map((cell) => cell.dataset.state),
        files: parseInt(row.cells[4].textContent || '0'),
        lead: document.querySelector('.lookup [role=status]').textContent,
        marks: [...reply.querySelectorAll('dt .state')].map((one) => one.classList[1]),
        tested: reply.querySelectorAll('dd')[3].textContent,
      }
    })
  })
  // A name that is a file type and a codec, or the ending of another format, may lead there.
  const names = list.map(({ name }) => name)
  const own = list.filter(
    ({ name, lead }) =>
      names.indexOf(name) === names.lastIndexOf(name) && lead.startsWith(name + '. '),
  )
  assert.ok(own.length > 400, `${own.length} of ${names.length} names find their row`)
  for (const { name, states, files, lead, marks, tested } of own) {
    assert.deepEqual(marks, states, name)
    assert.equal(/ all five platforms/.test(lead), !states.includes('planned'), name)
    assert.equal(/with limits|needs the FFmpeg add-on/.test(lead), states.includes('limited'), name)
    if (files) assert.equal(parseInt(tested), files, name)
    else assert.match(tested, /^Not in our test files/, name)
  }

  // A link can carry the question, and protected video leads to the feature list.
  await page.goto(origin + 'formats/?q=HEVC')
  assert.equal(await field.inputValue(), 'HEVC')
  assert.match(await answer.textContent(), /^Video codecH\.265 \/ HEVCPlays on all five/)
  await fits(page)
  await field.fill('widevine')
  await answer.getByRole('link', { name: 'See what works where' }).click()
  await page.waitForURL(origin + 'platforms/features/?q=DRM')
  assert.ok(await page.locator('.matrix tbody tr:visible').count())

  // A name on the wall opens its answer beside it, and leads to its row.
  await page.goto(origin + 'formats/')
  const name = page.locator('.wall a').first()
  const row = page.locator(await name.getAttribute('href'))
  assert.ok(await row.isHidden())
  await name.tap()
  const card = page.getByRole('dialog')
  const { x, y, width, height } = await card.boundingBox()
  assert.ok(x >= 0 && x + width <= 390 && y >= 0 && y + height <= 844)
  await page.keyboard.press('Escape')
  await card.waitFor({ state: 'hidden' })
  await name.tap()
  await card.getByRole('link', { name: 'Find it in the list' }).tap()
  const target = await row.boundingBox()
  assert.ok(target.y >= (await below(page)) && target.y < 844, `the row is at ${target.y}`)
  await fits(page)
})

test('the playing seek times and frame totals fit together on a small phone', async (t) => {
  const page = await open(t, { ...phone, viewport: { width: 320, height: 640 } })
  await page.goto(origin)
  await page.getByRole('link', { name: 'Seeking and dropped frames' }).tap()
  await page.waitForURL(origin + 'benchmarks/#motion')
  await page.evaluate(() => document.fonts.ready)
  const table = page.getByRole('region', { name: 'XVP playing through seeks' })
  assert.equal(await table.locator('tbody tr').count(), 4)
  assert.ok(await table.evaluate((el) => el.scrollWidth <= el.clientWidth))
  await fits(page, 'playing seeks')
})

test('a setup changes every chart of the benchmarks and keeps the place of the reader', async (t) => {
  const page = await open(t, { viewport: { width: 1280, height: 900 } })
  const setups = ['web', 'web-hls', 'web-dash', 'apple', 'apple-hls']
  const charts = page.locator('.setups .finding[data-setup]:visible')
  const shows = async (id) => {
    const shown = await charts.evaluateAll((all) => all.map((one) => one.dataset.setup))
    assert.equal(shown.join(), [id, id, id, id].join())
  }
  for (const width of [1280, 390]) {
    await page.setViewportSize({ width, height: 844 })
    await page.goto(origin + 'benchmarks/')
    await shows('web')
    const reading = page.locator('[data-question="memory"]')
    await reading.evaluate((node) => {
      scrollBy({ top: node.getBoundingClientRect().top - 200, behavior: 'instant' })
    })
    for (const id of [...setups.slice(1), 'web']) {
      const before = await reading.boundingBox()
      await press(page, `.setup label:has([value="${id}"])`)
      await shows(id)
      const { y } = await reading.boundingBox()
      assert.ok(Math.abs(y - before.y) < 1, `${id} moved the page from ${before.y} to ${y}`)
      await fits(page, id)
    }
    // Arrow keys choose too.
    await page.keyboard.press('ArrowRight')
    await shows('web-hls')

    // A line of the overview leads to its chart, and so does a shared link.
    const leads = async (id, link) => {
      await page.locator(`.setup [value="${id}"]:checked`).waitFor({ state: 'attached' })
      await shows(id)
      const bar = await box(page, '.setup')
      const { y } = await box(page, `.chapter:has(#${link}) h2`)
      assert.ok(y >= bar.y + bar.height - 1 && y < 422, `${link} at ${width}: ${y}`)
    }
    await page.locator('.glance a[href="#seek-apple"]').click()
    await leads('apple', 'seek-apple')
    await page.goto(origin + 'platforms/')
    await page.goto(origin + 'benchmarks/#memory-web-dash')
    await leads('web-dash', 'memory-web-dash')
  }

  // One slider goes through all test files and agrees with the table of them.
  const slider = page.getByRole('slider', { name: 'File' })
  const file = page.locator('.file')
  const said = {
    'Picture only': 'Picture without sound',
    'Sound only': 'Sound without picture',
    Neither: 'Does not play',
  }
  const table = await page
    .locator('table.files tbody tr')
    .evaluateAll((rows) =>
      rows.map((row) => [
        row.cells[0].textContent,
        [...row.querySelectorAll('td:not(.ours)')].map((cell) => cell.dataset.result),
      ]),
    )
  await slider.press('Home')
  for (const [title, results] of table) {
    assert.equal(await file.locator('strong').textContent(), title)
    const outcome = await file.locator('span').textContent()
    assert.equal(await slider.getAttribute('aria-valuetext'), `${title}. ${outcome}`)
    for (const [result, words] of Object.entries(said))
      assert.equal(outcome.includes(words), results.includes(result), title)
    await slider.press('ArrowRight')
  }
  assert.equal(await slider.inputValue(), String(table.length))

  // Without scripts every setup is on the page, and no control that cannot work.
  const plain = await page.another({ javaScriptEnabled: false })
  await plain.goto(origin + 'benchmarks/')
  assert.equal(await plain.locator('.finding[data-setup]:visible').count(), 4 * setups.length)
  assert.equal(await plain.locator('.setup:visible, .scrub:visible').count(), 0)
})
