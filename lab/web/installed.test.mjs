import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { readFileSync, rmSync } from 'node:fs'
import { createInterface } from 'node:readline'
import { test } from 'node:test'
import { chromium } from 'playwright'

test(
  'installed runner authenticates reports and resumes a repeated selection after reload',
  { timeout: 90000 },
  async (t) => {
    const child = spawn(
      process.execPath,
      [
        'lab/web/installed.mjs',
        '--software',
        '--case',
        'mp4-h264-aac',
        '--case',
        'missing',
        '--repeat',
        '2',
      ],
      { stdio: ['ignore', 'pipe', 'inherit'] },
    )
    t.after(() => {
      if (child.exitCode === null) child.kill()
    })
    const finished = once(child, 'exit')
    const lines = createInterface({ input: child.stdout })
    const [line] = await Promise.race([once(lines, 'line'), finished])
    assert.match(line, /^Open http:\/\/127\.0\.0\.1:\d+\/installed /)
    const url = line.split(' ')[1]
    const report = line.split(' ').at(-1)
    t.after(() => rmSync(report, { force: true }))
    const browser = await chromium.launch({ channel: 'chrome' })
    t.after(() => browser.close())
    const page = await browser.newPage()
    await page.goto(url)
    const token = (await page.content()).match(/const token="([^"]+)"/)[1]
    const origin = new URL(url).origin
    const post = async (source, key, index, status) =>
      (
        await fetch(url, {
          method: 'POST',
          headers: { origin: source, 'X-XVP-Run': key },
          body: JSON.stringify({ index, result: { status, reason: 'invalid' } }),
        })
      ).status
    assert.equal(await post('http://localhost:5173', token, 0, 'pass'), 403)
    assert.equal(await post(origin, 'bad', 0, 'pass'), 403)
    assert.equal(await post(origin, token, 1, 'control'), 409)
    assert.equal(await post(origin, token, 0, 'control'), 400)
    const start = () => page.getByRole('button', { name: 'Start checks' }).click()
    await start()
    await page.getByText(/1 \/ 4 · mp4-h264-aac/).waitFor()
    await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')))
    await page.getByText('Tab visibility changed. Resume to repeat this case.').waitFor()
    await page.getByRole('button', { name: 'Resume' }).click()
    await page.getByRole('button', { name: 'Stop after case' }).click()
    await page.getByRole('button', { name: 'Resume' }).waitFor()
    const read = () => JSON.parse(readFileSync(report, 'utf8'))
    assert.equal(read().results.length, 1)
    assert.equal(read().finished, undefined)
    assert.equal(read().results[0].decoder, 'FFmpeg · WASM')
    assert.equal(await page.locator('#decode-mode').inputValue(), 'auto')
    await page.locator('#volume').evaluate((slider) => {
      slider.value = '0'
      slider.dispatchEvent(new Event('input'))
    })
    await page.getByRole('button', { name: 'Resume' }).click()
    await page.getByText('Player muted. Reload to resume with silent lab output.').waitFor()
    assert.equal(read().results.length, 1)
    await page.reload()
    await start()
    await page.getByText('4 / 4 completed · 0 failed').waitFor({ timeout: 45000 })
    assert.equal((await finished)[0], 0)
    assert.equal(await page.locator('#state').count(), 0)
    assert.equal(await page.locator('code').textContent(), report)
    assert.equal(await page.getByText('2 passed · 2 expected faults detected').count(), 1)
    const data = read()
    assert.equal(data.installed, true)
    assert.equal(data.results[2].decoder, 'FFmpeg · WASM')
    assert.equal(data.browser, 'chrome')
    assert.ok(data.finished)
    assert.deepEqual(
      data.results.map((r) => [r.id, r.iteration, r.status]),
      [
        ['mp4-h264-aac', 1, 'pass'],
        ['missing', 1, 'control'],
        ['mp4-h264-aac', 2, 'pass'],
        ['missing', 2, 'control'],
      ],
    )
  },
)
