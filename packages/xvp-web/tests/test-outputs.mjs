import assert from 'node:assert/strict'

// Use the same lossless quadrants as the GPU checks. Only the small
// upper-left marker changes after one second.
export async function checkOutputs(page, base) {
  await page.evaluate(async (url) => {
    const p = window.player
    const bytes = await (await fetch(url)).blob()
    window.outputFile = new File([bytes], 'view.mov')
    await p.open(window.outputFile, { protocol: 'file' })
    const button = document.createElement('button')
    button.id = 'project'
    button.textContent = 'Show on another screen'
    button.onclick = () => {
      window.screenWindow = window.open('about:blank', '_blank', 'popup,width=360,height=240')
    }
    document.body.append(button)
  }, base + '/quadrants.mov')
  const [popup] = await Promise.all([
    page.waitForEvent('popup', { timeout: 5000 }),
    page.click('#project'),
  ])
  try {
    await page.evaluate(() => {
      const p = window.player
      const external = window.screenWindow.document
      window.outputCanvas = (doc, width, height) => {
        const canvas = doc.createElement('canvas')
        canvas.width = width
        canvas.height = height
        doc.body.append(canvas)
        return canvas
      }
      const main = document.querySelector('canvas')
      const a = (window.externalCanvas = window.outputCanvas(external, 200, 200))
      const b = (window.localCanvas = window.outputCanvas(document, 80, 80))
      const invalid = (canvas) => {
        let refused = false
        try {
          p.picture.attach(canvas)
        } catch {
          refused = true
        }
        if (!refused) throw Error('Invalid video output accepted')
      }
      invalid(main)
      invalid(document.createElement('canvas'))
      invalid(window.outputCanvas(document, 0, 10))
      window.primaryView = p.picture.attach(a)
      invalid(a)
      window.secondView = p.picture.attach(b, 'cover')
      invalid(window.outputCanvas(document, 20, 20))
      window.pixel = (canvas, x, y, r, g, blue) => {
        const pixel = canvas.getContext('2d').getImageData(x, y, 1, 1).data
        if ([r, g, blue].some((v, i) => Math.abs(pixel[i] - v) > 3))
          throw Error('Wrong output pixel ' + [x, y, pixel, r, g, blue])
      }
      window.pixel(a, 4, 4, 0, 0, 0)
      window.pixel(a, 4, 54, 255, 0, 0)
      window.pixel(b, 4, 4, 255, 0, 0)
      window.pixel(b, 70, 4, 0, 0, 255)
      window.pixel(b, 4, 70, 0, 255, 0)
      p.picture.setFilter((ctx) => {
        ctx.fillStyle = 'black'
        ctx.fillRect(0, 0, 480, 240)
      })
      p.seek(1.25)
    })
    await page.waitForFunction(
      () =>
        window.player.playback.state === 'paused' &&
        Math.abs(window.player.playback.currentTime - 1.25) < 0.001,
      null,
      { timeout: 5000 },
    )
    const externalPixel = await popup.evaluate(() =>
      Array.from(document.querySelector('canvas').getContext('2d').getImageData(4, 54, 1, 1).data),
    )
    assert.deepEqual(externalPixel, [0, 0, 0, 255])
    await page.evaluate(() => {
      const a = window.externalCanvas
      const b = window.localCanvas
      window.pixel(a, 40, 70, 255, 0, 0)
      window.pixel(b, 4, 4, 255, 0, 0)
      window.pixel(document.querySelector('canvas'), 120, 60, 0, 0, 0)
      a.height = 100
      window.primaryView.redraw()
      window.pixel(a, 4, 4, 0, 0, 0)
      window.pixel(a, 140, 40, 0, 0, 255)
      window.secondView.close()
      window.pixel(b, 4, 4, 0, 0, 0)
      window.replacementView = window.player.picture.attach(b, 'fill')
      window.secondView.close()
      window.pixel(b, 1, 1, 0, 0, 0)
      window.player.seek(0.6)
    })
    await page.waitForFunction(() => window.player.playback.state === 'paused', null, {
      timeout: 5000,
    })
    await page.evaluate(() => {
      window.pixel(window.externalCanvas, 4, 4, 255, 0, 0)
      window.pixel(window.localCanvas, 1, 1, 255, 0, 0)
    })
    await page.click('#play')
    await page.waitForFunction(() => window.player.playback.currentTime > 1.2, null, {
      timeout: 4000,
    })
    await page.evaluate(() => {
      window.pixel(window.externalCanvas, 4, 4, 0, 0, 0)
      window.pixel(window.localCanvas, 1, 1, 0, 0, 0)
    })
    await popup.close()
    await page.evaluate(async () => {
      window.primaryView.redraw()
      if (window.primaryView.active || !window.replacementView.active)
        throw Error('Lost both outputs')
      window.pixel(window.localCanvas, 68, 70, 255, 255, 255)
      await window.player.open(window.outputFile, { protocol: 'file' })
      if (window.replacementView.active) throw Error('View outlived source')
      window.replacementView.redraw()
      window.pixel(window.localCanvas, 68, 70, 0, 0, 0)
    })
  } finally {
    if (!popup.isClosed()) await popup.close()
  }
  console.log(
    'Passed independent window and local output pixels, resizing, seek, playback and retirement',
  )
}
