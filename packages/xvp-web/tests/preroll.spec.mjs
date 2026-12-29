import { expect, test, toggle } from './browser.mjs'

// Night Signal is 24 fps with keyframes every two seconds. Count only pictures
// transferred before the first paint of each seek, independently of how long
// loading the decoder, decoding the GOP or presenting that picture takes.
test('software seeks transfer at most one predecessor and paint the frame covering the target', async ({
  page,
}) => {
  test.setTimeout(75000)
  const timeout = 15000
  await page.goto('/')
  await page.locator('#stats').click()
  await page.locator('#decode-mode').selectOption('software')
  await expect(page.locator('#decoder')).toHaveText('FFmpeg · WASM', { timeout })
  await expect(page.locator('#state')).toHaveText('paused', { timeout })

  await page.evaluate(() => {
    const jobs = new WeakMap()
    const post = Worker.prototype.postMessage
    Worker.prototype.postMessage = function (message, ...args) {
      if (message?.track === 'video') {
        const job = {
          start: message.start,
          software: message.software,
          timestamps: [],
          bytes: 0,
        }
        window.seekJobs.push(job)
        // A pending read can draw and close a frame before the next listener runs.
        const receive = this.onmessage
        this.onmessage = function (event) {
          const { value, extra = [] } = event.data
          for (const frame of [value, ...extra]) {
            if (!(frame instanceof VideoFrame)) continue
            jobs.set(frame, job)
            if (job.firstPaint !== undefined) continue
            job.timestamps.push(frame.timestamp)
            job.bytes += frame.allocationSize()
          }
          return receive.call(this, event)
        }
      }
      return post.call(this, message, ...args)
    }
    const draw = CanvasRenderingContext2D.prototype.drawImage
    CanvasRenderingContext2D.prototype.drawImage = function (frame, ...args) {
      const result = draw.call(this, frame, ...args)
      const job = jobs.get(frame)
      if (job) {
        job.firstPaint ??= frame.timestamp
        job.lastPaint = frame.timestamp
      }
      return result
    }
  })

  const slider = page.locator('#seek')
  async function seek(seconds, expectedPTS) {
    await slider.evaluate((input, target) => {
      window.seekJobs = []
      input.valueAsNumber = target
      input.dispatchEvent(new Event('input'))
      input.dispatchEvent(new Event('change'))
    }, seconds)
    await page.waitForFunction(
      () => window.seekJobs.some((job) => job.firstPaint !== undefined),
      null,
      { timeout },
    )
    const transfers = await page.evaluate(() => window.seekJobs)
    expect(transfers).toHaveLength(1)
    const [job] = transfers
    expect(job.software).toBe(true)
    expect(job.start).toBeCloseTo(seconds, 6)
    expect(job.firstPaint).toBe(expectedPTS)
    expect(job.timestamps).toContain(expectedPTS)
    expect(
      job.timestamps.filter((pts) => pts < Math.round(seconds * 1e6)).length,
    ).toBeLessThanOrEqual(1)
    // At most six queued pictures plus a predecessor displaced by an exact
    // match. Browsers can expose a different pixel layout from source I420.
    expect(job.timestamps.length).toBeLessThanOrEqual(7)
    expect(job.bytes).toBeGreaterThan(0)
    expect(job.bytes).toBeLessThanOrEqual(7 * 1920 * 1080 * 4)
  }

  // With no successor to trigger release, the final picture must drain at EOF.
  await seek(59.99, 59958333)
  await expect(page.locator('#state')).toHaveText('paused')
  expect(await slider.evaluate((input) => input.valueAsNumber)).toBeCloseTo(59.99, 2)

  // A step from an off-grid seek must also rewind the audio and caption clock
  // to the preceding PTS, even though its pixels never crossed the worker.
  await page.locator('#tools').click()
  await page.locator('#step-back').click()
  await page.waitForFunction(() => window.seekJobs[1]?.firstPaint !== undefined, null, { timeout })
  const back = await page.evaluate(() => window.seekJobs[1])
  expect(back.start).toBeCloseTo(59.916667, 6)
  expect(back.firstPaint).toBe(59916667)
  await expect(page.locator('#state')).toHaveText('paused')
  expect(await slider.evaluate((input) => input.valueAsNumber)).toBeCloseTo(59.92, 2)
  await page.locator('#tools').click()

  await seek(5.75, 5750000)
  await expect(page.locator('#state')).toHaveText('paused')
  expect(await slider.evaluate((input) => input.valueAsNumber)).toBeCloseTo(5.75, 2)
  await toggle(page)
  await expect
    .poll(() => slider.evaluate((input) => input.valueAsNumber), { timeout })
    .toBeGreaterThan(5.9)
  await seek(11.77, 11750000)
  await page.waitForFunction(
    () =>
      document.querySelector('#state').textContent === 'playing' &&
      document.querySelector('xvp-player').currentTime >= 12 &&
      window.seekJobs[0].lastPaint >= 12000000,
    null,
    { timeout },
  )
})
