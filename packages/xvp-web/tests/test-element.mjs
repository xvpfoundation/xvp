import assert from 'node:assert/strict'

/** The finished player in the project of somebody else, who has only the package. */
export async function checkElement(page, url) {
  await page.evaluate((source) => window.element.open({ source, title: 'A film' }), url)
  const button = (name) => page.locator('xvp-player').getByRole('button', { name })
  await button('Play video').click()
  const reaches = (seconds) =>
    page.waitForFunction(
      (time) => window.element.state === 'playing' && window.element.currentTime > time,
      seconds,
      { timeout: 8000 },
    )
  await reaches(0.3)
  assert.equal(await page.title(), 'A film')
  // The preload has to name the file that the SDK then loads.
  const engine = await page.evaluate(() => ({
    preload: document.querySelector('link[rel=preload][as=fetch]').href,
    loaded: performance
      .getEntriesByType('resource')
      .map(({ name }) => name)
      .filter((name) => name.includes('xvp_bg')),
  }))
  assert.deepEqual([...new Set(engine.loaded)], [engine.preload])

  await page.locator('xvp-player').hover()
  await button('Settings').click()
  await page.locator('xvp-player #menu').getByText('Playback speed').click()
  await page.locator('xvp-player #menu').getByText('1.5').click()
  await page.waitForFunction(() => window.player.playbackRate === 1.5, null, { timeout: 2000 })

  // It leaves nothing behind.
  await page.evaluate(() => window.element.remove())
  await page.waitForFunction(() => !window.element.player, null, { timeout: 2000 })
  assert.equal(await page.evaluate(() => window.element.state), 'idle')
  console.log('Passed the finished player from its own import, with its menu and removal')
}
