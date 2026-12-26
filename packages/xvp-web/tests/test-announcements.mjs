import assert from 'node:assert/strict'

// Observe text additions to the polite region, excluding decorative markup.
// Actual speech and interruption behavior still require assistive technology.
export async function checkAnnouncements(page, base) {
  const overlay = page.locator('[data-xvp-captions]')
  await page.evaluate(async (url) => {
    const p = window.player
    await p.open(url, { protocol: 'file' })
    const box = document.querySelector('[data-xvp-captions]')
    if (box.ariaLive !== 'off') throw Error('Announcements must be opt-in')
    p.subtitles.setStyle({ announce: true })
    window.added = []
    window.updates = new MutationObserver((records) => {
      for (const row of records)
        for (const child of row.addedNodes) {
          if (child.nodeType !== 1 || child.closest('[aria-hidden=true]')) continue
          if (child.textContent) window.added.push(child.textContent)
        }
    })
    window.updates.observe(box, { subtree: true, childList: true })
    p.subtitles.load(
      'WEBVTT\n\n00:00.000 --> 00:04.000\n<i>First phrase</i>\n\n00:01.000 --> 00:02.000\nNext phrase\n\n00:05.000 --> 00:06.000\nFirst phrase\n',
    )
  }, base + '/stamped-raw.mp4')
  async function check(time, expected, added) {
    if (time) await page.evaluate((t) => window.player.seek(t), time)
    await page.waitForFunction(
      ({ t, words }) => {
        const state = window.player.playback
        return (
          state.state === 'paused' &&
          Math.abs(state.currentTime - t) < 0.05 &&
          state.activeCues.map((c) => c.text).join('|') === words
        )
      },
      { t: time, words: expected.join('|') },
      { timeout: 5000 },
    )
    assert.deepEqual(await page.evaluate(() => window.added.splice(0)), added)
    const snapshot = await overlay.ariaSnapshot()
    for (const text of ['First phrase', 'Next phrase'])
      assert.equal(snapshot.split(text).length - 1, Number(expected.includes(text)), snapshot)
  }
  await check(0, ['First phrase'], ['First phrase'])
  await check(1.25, ['First phrase', 'Next phrase'], ['Next phrase'])
  await check(2.5, ['First phrase'], [])
  await page.evaluate(() =>
    window.player.subtitles.setStyle({ announce: true, size: 28, hidden: true }),
  )
  await check(2.5, ['First phrase'], [])
  await check(4.5, [], [])
  await check(5.25, ['First phrase'], ['First phrase'])
  await page.evaluate(() => {
    window.updates.disconnect()
    window.player.subtitles.setStyle({})
  })
  assert.equal(await overlay.getAttribute('aria-live'), 'off')
  assert.equal(await overlay.locator('[data-xvp-announcements]').count(), 0)
  assert.equal(await overlay.locator('span').innerText(), 'First phrase')
  await page.evaluate(async (url) => {
    window.player.subtitles.setStyle({ announce: true })
    await window.player.open(url, { protocol: 'file' })
  }, base + '/stamped-raw.mp4')
  assert.ok(!(await overlay.ariaSnapshot()).includes('First phrase'))
  console.log(
    'Passed overlapping and repeated captions, hidden visual text, opt-out and replacement',
  )
}
