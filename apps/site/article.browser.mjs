// Run with the local site, root Playwright dependency and Google Chrome.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { chromium } from '@playwright/test'
import { local } from './origin.mjs'

async function open(t, id, options = {}) {
  const browser = await chromium.launch({ channel: 'chrome' })
  t.after(() => browser.close())
  const page = await browser.newPage(options)
  page.setDefaultTimeout(7500)
  await page.goto(local + '/articles/how-video-works/')
  await page.locator('#' + id).scrollIntoViewIfNeeded()
  return page
}

test('a missing picture leaves the other frame comparisons usable', async (t) => {
  const page = await open(t, 'beam-motion-lab')
  const errors = []
  page.on('pageerror', (error) => errors.push(error.message))
  await page.route('**/frames/difference-1.jpg', (route) => route.abort())
  await page.locator('#beam-diff-lab').scrollIntoViewIfNeeded()
  await page.getByText('This frame couldn’t load.', { exact: true }).waitFor()
  await page.locator('#bd-delta').fill('6')
  await page.waitForFunction(() => {
    const canvas = document.querySelector('#beam-diff-lab canvas')
    return canvas
      .getContext('2d')
      .getImageData(0, 0, canvas.width, canvas.height)
      .data.some(Boolean)
  })
  assert.deepEqual(errors, [])
})

test('the frame slider waits for its clip just like Play', async (t) => {
  const page = await open(t, 'beam-motion-lab')
  const slider = page.locator('#vl-frame')
  assert.ok(await slider.isDisabled())
  await page.locator('#vector-lab').scrollIntoViewIfNeeded()
  await page.waitForFunction(() => !document.getElementById('vl-run').disabled)
  assert.ok(await slider.isEnabled())
})

test('the lines belong to the frame that the video shows', async (t) => {
  const page = await open(t, 'vector-lab', { viewport: { width: 390, height: 844 } })
  const lab = page.locator('#vector-lab')
  const button = (name) => lab.getByRole('button', { name, exact: true })
  const slider = lab.getByRole('slider')
  await button('Lines only').click()
  // The share of the canvas that is not empty.
  const drawn = () =>
    lab.locator('canvas').evaluate((canvas) => {
      const { data } = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height)
      let count = 0
      for (let i = 0; i < data.length; i += 4) count += data[i] > 60 ? 1 : 0
      return count / (data.length / 4)
    })
  for (const scene of ['Landing', 'Underwater']) {
    await button(scene).click()
    await page.waitForFunction(() => !document.getElementById('vl-run').disabled)
    await slider.fill('1')
    await lab.getByText('This frame is a keyframe.').waitFor()
    assert.equal(await drawn(), 0, scene)
    await slider.fill('14')
    await lab.getByText(/This is a [PB]-frame\. \d+% of its blocks/).waitFor()
    await page.waitForFunction(
      () => Math.floor(document.querySelector('#vector-lab video').currentTime * 24) === 13,
    )
    assert.ok((await drawn()) > 0.005, scene)
    assert.equal(await lab.locator('#vl-count').textContent(), '14 of 96')
  }
  await button('Play').click()
  await page.waitForFunction(() => document.getElementById('vl-frame').value > 20)
  await button('Pause').click()
})

test('a picture grows from its patterns and loses them to rounding', async (t) => {
  const page = await open(t, 'pattern-lab', { viewport: { width: 320, height: 760 } })
  const lab = page.locator('#pattern-lab')
  await page.waitForFunction(() => !document.getElementById('pl-run').disabled)
  // How far the picture is from the original, for each color of each pixel.
  const error = () =>
    page.evaluate(async () => {
      const image = new Image()
      image.src = 'frames/patterns.jpg'
      await image.decode()
      const canvas = document.querySelector('.pl-picture canvas')
      const copy = new OffscreenCanvas(canvas.width, canvas.height).getContext('2d')
      copy.drawImage(image, 0, 0)
      const [a, b] = [copy, canvas.getContext('2d')].map(
        (view) => view.getImageData(0, 0, canvas.width, canvas.height).data,
      )
      return a.reduce((sum, value, i) => sum + Math.abs(value - b[i]), 0) / ((a.length / 4) * 3)
    })
  const patterns = lab.getByRole('slider', { name: 'Patterns' })
  const rounding = lab.getByRole('slider', { name: 'Rounding' })
  const read = async () => Number((await lab.locator('#pl-read').textContent()).match(/\d+/)[0])
  const flat = await error()
  assert.equal(await read(), 1)
  await rounding.fill('0')
  await patterns.fill('64')
  assert.ok((await error()) < 1.5, 'all patterns give the picture back')
  const sharp = await read()
  await rounding.fill('12')
  assert.ok((await error()) > 3)
  assert.ok((await read()) < sharp / 2)
  await rounding.fill('4')
  await lab.getByRole('button', { name: 'Build picture' }).click()
  await page.waitForFunction(() => document.getElementById('pl-count').value > 8)
  await lab.getByRole('button', { name: 'Stop' }).click()
  assert.ok((await error()) < flat)
})

test('the simulation tries the browser, then XVP, then FFmpeg', async (t) => {
  const page = await open(t, 'repair')
  const chosen = async () => [
    await page.locator('#chosen-v').textContent(),
    await page.locator('#chosen-a').textContent(),
  ]
  assert.equal(await page.locator('#engine-note').getAttribute('data-engine'), 'xvp')
  assert.deepEqual(await chosen(), ['Browser', 'None'])
  for (const box of ['XVP audio', 'FFmpeg audio', 'FFmpeg video'])
    await page.getByLabel(box + ' decoder').check()
  assert.deepEqual(await chosen(), ['Browser', 'XVP'])
  await page.getByLabel('XVP audio decoder').uncheck()
  assert.deepEqual(await chosen(), ['Browser', 'FFmpeg'])
  await page.getByLabel('Browser video decoder').uncheck()
  assert.deepEqual(await chosen(), ['FFmpeg', 'FFmpeg'])
  await page.locator('#repair-reset').click()
  assert.deepEqual(await chosen(), ['Browser', 'None'])
})
