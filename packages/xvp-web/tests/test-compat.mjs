import assert from 'node:assert/strict'
import { copyFileSync, writeFileSync, readFileSync } from 'node:fs'
import { join } from 'node:path'

export function compatibility(root, version) {
  for (const file of ['web-0.1.0.d.ts', 'legacy.ts'])
    copyFileSync(new URL('./compat/' + file, import.meta.url), join(root, file))
  // The declarations of the package, with those of its errors in the same file. Nothing
  // is released yet, so renew them with a change of the interface. From then on they stay.
  // Check all previously named types remain importable, even those used
  // only indirectly by a consumer of the old factory.
  const baseline = readFileSync(join(root, 'web-0.1.0.d.ts'), 'utf8')
  const types = [...baseline.matchAll(/^export (?:type|interface) (\w+)/gm)].map((m) => m[1])
  assert.equal(types.length, 85)
  writeFileSync(join(root, 'names.ts'), 'export type {' + types.join(',') + "} from 'xvp-web'\n")
  const pkg = JSON.parse(
    readFileSync(join(root, 'node_modules', 'xvp-web', 'package.json'), 'utf8'),
  )
  assert.equal(pkg.version, version)
  assert.ok(
    readFileSync(join(root, 'node_modules', 'xvp-web', 'README.md'), 'utf8').includes(
      'xvp-web-' + version + '.tgz',
    ),
  )
}

export async function checkCompatibility(page, url, version) {
  assert.equal(await page.evaluate(() => window.version), version)
  await page.evaluate((source) => window.app.load(source), url)
  await page.evaluate(() => window.app.seek(2.38))
  await page.waitForFunction(
    () =>
      window.player.playback.state === 'paused' &&
      Math.abs(window.player.playback.currentTime - 2.38) < 0.001,
    null,
    { timeout: 5000 },
  )
  const stamp = await page.evaluate(() => {
    const source = document.querySelector('canvas')
    const ctx = new OffscreenCanvas(100, 50).getContext('2d')
    ctx.drawImage(source, 0, 0, 100, 50)
    const pixels = ctx.getImageData(0, 0, 100, 50).data
    let bits = 0
    for (let i = 0; i < 5; i++) if (pixels[4 * (202 + 5 * i)] > 128) bits |= 1 << i
    return bits / 4
  })
  assert.equal(stamp, 2.25)
  await page.click('#play')
  try {
    await page.waitForFunction(() => window.app.points.some((t) => t > 2.65), null, {
      timeout: 5000,
    })
  } catch (error) {
    const details = await page.evaluate(() => {
      const { state, currentTime, presented, dropped, retries } = window.player.playback
      const { points } = window.app
      return {
        state,
        currentTime,
        presented,
        dropped,
        retries,
        count: points.length,
        first: points[0],
        last: points.at(-1),
        visibility: document.visibilityState,
        clock: window.clockTrace?.(),
      }
    })
    throw new Error('Legacy subscription stalled ' + JSON.stringify(details), { cause: error })
  }
  await page.evaluate(() => window.app.close())
  assert.equal(await page.locator('#stage>*').count(), 0)
  console.log(
    'Passed 0.1.0 factory, named types, queue, picture, subscription and destroy on',
    version,
  )
}
