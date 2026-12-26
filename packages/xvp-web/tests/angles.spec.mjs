import { expect, test } from './browser.mjs'
import { angleFixture } from './test-angles.mjs'

test('embedded camera angles change picture and retain the audio choice', async ({ page }) => {
  const buffer = angleFixture()
  const pending = Promise.withResolvers()
  await page.route('**/*.wasm', async (route) => {
    await pending.promise
    await route.continue()
  })
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  const file = page.locator('#file')
  await file.setInputFiles({ name: 'views.mp4', mimeType: 'video/mp4', buffer })
  pending.resolve()
  const angle = page.getByLabel('Camera angle')
  const audio = page.locator('#audio-track')
  await expect(angle).toHaveValue('0')
  await audio.selectOption('3')
  await expect(audio).toHaveAttribute('aria-busy', 'false')
  await angle.selectOption('2')
  const side = () =>
    page
      .locator('#screen canvas')
      .first()
      .evaluate((canvas) => {
        const [r, , b] = canvas
          .getContext('2d')
          .getImageData(canvas.width / 2, canvas.height / 2, 1, 1).data
        return canvas.width === 320 && r < 40 && b > 220
      })
  await expect.poll(side).toBe(true)
  await expect(audio).toHaveValue('3')
  await expect(angle).toHaveValue('2')
  await angle.selectOption('0')
  await expect.poll(side).toBe(false)
  await expect(page.locator('#screen canvas').first()).toHaveAttribute('width', '480')
  await expect(audio).toHaveValue('3')
  await file.setInputFiles('testdata/Tracks.mkv')
  await expect(angle).toBeHidden()
})
