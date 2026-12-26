import assert from 'node:assert/strict'

export async function checkFilter(page, base) {
  const title = base + '/movie.mp4'
  await page.evaluate(async (url) => {
    const p = window.player
    p.volume = 0
    await p.open(url, { protocol: 'file' })
    const canvas = document.querySelector('canvas')
    const picture = () => canvas.toDataURL()
    const before = picture()
    const paint = (ctx) => {
      ctx.fillStyle = '#ff0033'
      ctx.fillRect(0, 0, ctx.canvas.width, ctx.canvas.height)
    }
    const pixels = () => canvas.getContext('2d').getImageData(0, 0, 1, 1).data.join(',')
    const snapshot = async () => {
      const image = await createImageBitmap(await p.snapshot())
      const copy = document.createElement('canvas')
      copy.width = image.width
      copy.height = image.height
      copy.getContext('2d', { alpha: false }).drawImage(image, 0, 0)
      image.close()
      return copy.toDataURL()
    }
    const original = await snapshot()
    p.picture.setFilter(paint)
    await Promise.resolve()
    if (pixels() !== '255,0,51,255' || picture() === before) throw Error('No filtered picture')
    if ((await snapshot()) !== original) throw Error('Snapshot changed')
    p.picture.setFilter(null)
    if (picture() !== before) throw Error('Stale effect')
    for (const bad of [
      (ctx) => {
        paint(ctx)
        throw Error('PRIVATE')
      },
      (ctx) => {
        ctx.canvas.width = 8
      },
      async (ctx) => {
        paint(ctx)
        throw Error('ASYNC')
      },
    ]) {
      p.picture.setFilter(bad)
      await Promise.resolve()
      if (!p.playback.filterFailed || p.playback.state !== 'paused' || picture() !== before)
        throw Error('Filter failure damaged playback')
    }
    window.custom = document.createElement('canvas')
    window.custom.width = 64
    window.custom.height = 36
    window.rendered = []
    p.picture.setFilter((ctx, position) => {
      const copy = window.custom.getContext('2d')
      copy.drawImage(ctx.canvas, 0, 0, 64, 36)
      window.rendered.push(position)
      ctx.fillStyle = '#ff0033'
      ctx.fillRect(0, 0, 12, 12)
      ctx.translate(100, 100)
    })
    await Promise.resolve()
    window.initial = window.custom.toDataURL()
  }, title)
  await page.click('#play')
  await page.waitForFunction(
    () => window.player.playback.currentTime > 0.6 && window.rendered.length >= 5,
    null,
    { timeout: 5000 },
  )
  assert.ok(
    await page.evaluate(async () => {
      const p = window.player
      const px = () =>
        document.querySelector('canvas').getContext('2d').getImageData(0, 0, 1, 1).data.join(',')
      const before = px()
      p.pause()
      const paused = px()
      await Promise.resolve()
      if (before !== paused || paused !== px()) throw Error('Pause exposed an unfiltered picture')
      return (
        !p.playback.filterFailed &&
        window.custom.toDataURL() !== window.initial &&
        document
          .querySelector('canvas')
          .getContext('2d')
          .getImageData(0, 0, 1, 1)
          .data.join(',') === '255,0,51,255'
      )
    }),
  )
  await page.evaluate(() => {
    const p = window.player
    p.picture.setFilter((ctx, position) => {
      if (position < 2) {
        ctx.fillStyle = 'red'
        ctx.fillRect(0, 0, ctx.canvas.width, ctx.canvas.height)
        p.seek(3.25)
      }
    })
  })
  await page.waitForFunction(
    () =>
      window.player.playback.state === 'paused' &&
      Math.abs(window.player.playback.currentTime - 3.25) < 0.02,
    null,
    { timeout: 5000 },
  )
  await page.evaluate(async (origin) => {
    const p = window.player
    if (p.playback.filterFailed) throw Error('Reentrant seek')
    const clean = document.querySelector('canvas').toDataURL()
    p.picture.setFilter(null)
    if (document.querySelector('canvas').toDataURL() !== clean) throw Error('Stale draw')
    let called = false
    p.picture.setFilter(() => {
      called = true
    })
    await p.open(origin + '/vod.mpd', { protocol: 'dash' })
    if (called) throw Error('Replaced source called filter')
    try {
      p.picture.setFilter(() => {})
    } catch {
      return
    }
    throw Error('Accepted browser output')
  }, base)
  console.log(
    'Passed custom file rendering, snapshot isolation, reentrant seek and filter fallback',
  )
}
