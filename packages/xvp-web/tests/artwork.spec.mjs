import { expect, test } from './browser.mjs'
import { artworkFixture } from './test-artwork.mjs'

test('audio cover and plain text tags clear on source replacement', async ({ page }) => {
  const { song } = artworkFixture()
  await page.goto('/')
  const file = page.locator('#file')
  await file.setInputFiles({ name: 'song.mp3', mimeType: 'audio/mpeg', buffer: song })
  const cover = page.locator('#audio-stage img')
  await expect(cover).toBeVisible()
  expect(await cover.evaluate((node) => [node.naturalWidth, node.naturalHeight])).toEqual([
    480, 270,
  ])
  await expect(page.locator('#name')).toHaveText('أغنية <i>signal</i>')
  await expect(page.locator('#name i')).toHaveCount(0)
  await expect(page.locator('#format')).toContainText('Élodie · Sea & Sky')
  await page.locator('#mute').click()
  await page.locator('#play').click()
  await page.waitForFunction(() => document.querySelector('xvp-player').currentTime > 0.3)
  const url = await cover.getAttribute('src')
  await page.locator('#sample').click()
  await expect(cover).toBeHidden()
  await expect(page.locator('#name')).toHaveText('Night Signal')
  expect(
    await page.evaluate(
      (address) =>
        fetch(address).then(
          () => false,
          () => true,
        ),
      url,
    ),
  ).toBe(true)
})
