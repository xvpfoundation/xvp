import { test as base } from '@playwright/test'

export { expect } from '@playwright/test'

// Long-lived headless Chrome processes on macOS can exit partway through
// unrelated tests. Give only Chrome its own process for each case there.
// Firefox and WebKit can keep Playwright's normal per-worker browser.
const own =
  process.platform !== 'darwin' || (process.env.XVP_BROWSER ?? 'chrome') !== 'chrome'
    ? base
    : base.extend({
        context: async ({ playwright, browserName, channel, headless, baseURL }, use) => {
          const browser = await playwright[browserName].launch({ channel, headless })
          try {
            const context = await browser.newContext({ baseURL })
            await use(context)
            await context.close()
          } finally {
            await browser.close()
          }
        },
      })

/** The player keeps its parts in a shadow root. Locators reach them, and code in the page finds
 * them with `part`. A page that a test opens by itself needs this too. */
export const prepare = (page) =>
  page.addInitScript(() => {
    window.part = (selector) =>
      document.querySelector('xvp-player')?.shadowRoot.querySelector(selector) ?? null
  })

export const test = own.extend({
  page: async ({ page }, use) => {
    await prepare(page)
    await use(page)
  },
})

/** Run a function in the page with the player element. */
export const ask = (page, run, detail) => page.locator('xvp-player').evaluate(run, detail)

/** Press the play button. The controls hide while a video plays, and a pointer brings them back. */
export async function toggle(page) {
  const { width, height } = await page.locator('#stage').boundingBox()
  await page.locator('#stage').hover({ position: { x: width / 3, y: height / 3 } })
  await page.locator('#play').click()
}

/** Move the playhead with the slider, as a drag does. */
export const seek = (page, seconds) =>
  page.locator('#seek').evaluate((input, target) => {
    input.valueAsNumber = target
    input.dispatchEvent(new Event('input'))
    input.dispatchEvent(new Event('change'))
  }, seconds)

/** Give the SDK a subtitle document. Returns why it refuses one, or nothing. */
export const loadSubtitles = (page, text) =>
  ask(
    page,
    ({ player }, document) => {
      try {
        player.subtitles.load(document)
        return ''
      } catch (error) {
        return error.message
      }
    },
    text,
  )

/** How the slider paints what is loaded. */
export const loaded = (page) =>
  page.locator('#loaded').evaluate((bar) => getComputedStyle(bar).backgroundImage)
