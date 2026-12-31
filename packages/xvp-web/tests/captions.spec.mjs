import { readFile } from 'node:fs/promises'
import { expect, loadSubtitles, seek, test, toggle } from './browser.mjs'

import { styledFixture } from './test-ass.mjs'
import { bitmapFixture, displaySet } from './test-bitmap.mjs'

test('a second ASS language keeps its attached font until the viewer opts out', async ({
  page,
}) => {
  const { bytes } = styledFixture()
  await page.goto('/')
  await page.locator('#stats').click()
  await page
    .locator('#file')
    .setInputFiles({ name: 'signs.mkv', mimeType: 'video/x-matroska', buffer: bytes })
  await expect(page.locator('#name')).toHaveText('signs.mkv')
  await expect(page.locator('#state')).toHaveText('paused')
  const host = page.locator('xvp-player')
  await host.evaluate(({ player: { subtitles } }) => {
    subtitles.setStyle({ authored: true, embeddedFonts: true })
    subtitles.load('WEBVTT\n\n00:00.000 --> 00:01.000\nOne\n\n00:01.000 --> 00:04.000\nTwo')
    subtitles.selectSecond(subtitles.list[0].index)
  })
  const glyph = page.locator('[data-xvp-captions]').getByText('\uea60')
  const embedded = () =>
    host.evaluate(
      ({ player }) =>
        player.playback.activeCues.find((c) => c.text === '\uea60' && c.secondary)?.appearance
          ?.embedded,
    )
  await expect.poll(embedded).toBe(true)
  await expect(glyph).toHaveCSS('font-family', /XvpSubtitle/)
  await seek(page, 2)
  await expect(page.locator('[data-xvp-captions]').getByText('Two')).toBeVisible()
  await expect(glyph).toHaveCSS('font-family', /XvpSubtitle/)
  await host.evaluate(({ player }) => player.subtitles.setStyle({ authored: true }))
  await expect.poll(embedded).toBe(false)
  await expect(glyph).not.toHaveCSS('font-family', /XvpSubtitle/)
  expect(
    await page.evaluate(
      () => [...document.fonts].filter((f) => f.family.includes('XvpSubtitle')).length,
    ),
  ).toBe(0)
})

test('two bitmap languages stack, seek and clear independently', async ({ page }) => {
  await page.goto('/')
  await page.locator('#stats').click()
  await expect(page.locator('#state')).toHaveText('paused')
  await page
    .locator('#file')
    .setInputFiles({ name: 'both.mkv', mimeType: 'video/x-matroska', buffer: bitmapFixture() })
  await expect(page.locator('#name')).toHaveText('both.mkv')
  const host = page.locator('xvp-player')
  await expect.poll(() => host.evaluate(({ player }) => player?.subtitles.list.length)).toBe(3)
  await seek(page, 1.3)
  await host.evaluate(({ player: { subtitles } }) => {
    subtitles.select(subtitles.list[0].index)
    subtitles.selectSecond(subtitles.list[1].index)
  })
  const pictures = page.locator('[data-xvp-bitmap]')
  const paired = async () => {
    await expect(pictures).toHaveCount(2)
    await expect
      .poll(() =>
        pictures.evaluateAll((images) => {
          const [a, b] = images
            .map((image) => image.getBoundingClientRect())
            .sort((left, right) => left.top - right.top)
          return a.height > 0 && a.height < b.height && a.bottom <= b.top
        }),
      )
      .toBe(true)
  }
  await paired()
  await host.evaluate(({ player: { subtitles } }) =>
    subtitles.selectSecond(subtitles.list[2].index),
  )
  await paired()
  await seek(page, 2.7)
  await expect(pictures).toHaveCount(0)
  await seek(page, 1.3)
  await paired()
  await host.evaluate(
    ({ player: { subtitles } }, bytes) => subtitles.loadSecond(Uint8Array.from(bytes)),
    [...displaySet(0, true)],
  )
  await paired()
  await host.evaluate(({ player: { subtitles } }) => subtitles.selectSecond(null))
  await expect(pictures).toHaveCount(1)
  await host.evaluate(({ player: { subtitles } }) => subtitles.select(null))
  await expect(pictures).toHaveCount(0)
})

test('dropping a disc subtitle file keeps the current title', async ({ page }) => {
  await page.goto('/')
  await page.locator('#stats').click()
  await expect(page.locator('#state')).toHaveText('paused')
  await seek(page, 4)
  await page.evaluate(
    (data) => {
      const dataTransfer = new DataTransfer()
      dataTransfer.items.add(new File([Uint8Array.from(data)], 'Film.SUP', { type: 'video/mp2t' }))
      document.dispatchEvent(new DragEvent('drop', { dataTransfer }))
    },
    [...displaySet(3, true)],
  )
  await expect(page.locator('[data-xvp-bitmap]')).toBeVisible()
  await expect(page.locator('#state')).toHaveText('paused')
  expect(await page.locator('xvp-player').evaluate((player) => player.currentTime)).toBeCloseTo(
    4,
    1,
  )
})

test('Blu-ray pictures survive seeks, delays and a broken replacement', async ({ page }) => {
  await page.goto('/')
  await page.locator('#stats').click()
  await expect(page.locator('#state')).toHaveText('paused')
  await page.locator('#text-track').selectOption('')
  const image = page.locator('[data-xvp-bitmap]')
  const load = (data) =>
    page.locator('xvp-player').evaluate(
      ({ player }, bytes) => {
        player.subtitles.load(Uint8Array.from(bytes))
      },
      [...data],
    )
  await load(Buffer.concat([displaySet(0, true), displaySet(2, false)]))
  await expect(image).toBeVisible()
  expect(
    await image.evaluate((c) => [...c.getContext('2d').getImageData(5, 5, 1, 1).data]),
  ).toEqual([255, 255, 255, 255])
  await expect(load(displaySet(0, true).subarray(0, 25))).rejects.toThrow()
  await expect(image).toBeVisible()
  await seek(page, 3)
  await expect(image).toHaveCount(0)
  await page.locator('xvp-player').evaluate(({ player }) => player.subtitles.setDelay(2))
  await expect(image).toBeVisible()
  await seek(page, 0)
  await expect(image).toHaveCount(0)
  await seek(page, 2.5)
  await expect(image).toBeVisible()
  await loadSubtitles(page, null)
  await expect(image).toHaveCount(0)
})

test('TTML follows relative timing through seeks and rejects unsafe replacements', async ({
  page,
}) => {
  await page.goto('/')
  await page.locator('#stats').click()
  await expect(page.locator('#state')).toHaveText('paused')
  // The bundled English track also has cues at both seek targets.
  await page.locator('#text-track').selectOption('')
  const load = (text) => loadSubtitles(page, text)
  await load(`<tt xmlns="http://www.w3.org/ns/ttml" xmlns:tts="http://www.w3.org/ns/ttml#styling">
    <body><div dur="4s">
      <p>مرحبا<br/><span tts:fontWeight="bold">🌅 &amp; &lt;img src=x&gt;</span></p>
    </div><div begin="00:00:04.000" dur="4s">
      <p begin="500ms">Next<span begin="2s"> late</span></p>
    </div></body></tt>`)
  const overlay = page.locator('[data-xvp-captions]')
  await expect(overlay.locator('b')).toHaveText('🌅 & <img src=x>')
  expect(await overlay.textContent()).toBe('مرحبا\n🌅 & <img src=x>')
  await expect(overlay.locator('img')).toHaveCount(0)
  await page.keyboard.press('ArrowRight')
  await expect(overlay).toHaveText('Next')
  expect(await load('<!DOCTYPE tt><tt><body><p dur="10s">Unsafe</p></body></tt>')).toContain('TTML')
  await expect(overlay).toHaveText('Next')
  await page.keyboard.press('ArrowRight')
  await expect(overlay).toBeEmpty()
  await page.keyboard.press('ArrowLeft')
  await expect(overlay).toHaveText('Next')
})

test('IMSC images follow the picture, delay and seeks without leaving empty text cues', async ({
  page,
}) => {
  await page.goto('/')
  await page.locator('#stats').click()
  await expect(page.locator('#state')).toHaveText('paused')
  await page.locator('#text-track').selectOption('')
  const png =
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg=='
  const document =
    '<tt xmlns="http://www.w3.org/ns/ttml" xmlns:s="http://www.w3.org/ns/ttml#styling" s:extent="4px 4px">' +
    '<head><layout><region xml:id="r" s:origin="1px 2px" s:extent="1px 1px"/></layout></head>' +
    '<body><div region="r" begin="1s" end="3s"><image type="image/png" s:extent="1px 1px" src="data:image/png;base64,' +
    png +
    '"/></div></body></tt>'
  expect(await loadSubtitles(page, document)).toBe('')
  const host = page.locator('xvp-player')
  const image = page.locator('[data-xvp-bitmap]')
  await expect(image).toHaveCount(0)
  await seek(page, 2)
  await expect(image).toBeVisible()
  expect(
    await image.evaluate((canvas) => [
      canvas.style.left,
      canvas.style.top,
      canvas.style.width,
      canvas.style.height,
      ...canvas.getContext('2d').getImageData(0, 0, 1, 1).data,
    ]),
  ).toEqual(['25%', '50%', '25%', '25%', 255, 0, 0, 255])
  expect(await host.evaluate(({ player }) => player.playback.activeCues)).toEqual([])
  await host.evaluate(({ player }) => player.subtitles.setDelay(3))
  await expect(image).toHaveCount(0)
  await seek(page, 5)
  await expect(image).toBeVisible()
  await seek(page, 7)
  await expect(image).toHaveCount(0)
  await seek(page, 5)
  await expect(image).toBeVisible()
  expect(await loadSubtitles(page, null)).toBe('')
  await expect(image).toHaveCount(0)
})

test('two languages fit over the controls at large sizes and grow again after a resize', async ({
  page,
}) => {
  await page.goto('/')
  await page.locator('#stats').click()
  await expect(page.locator('#state')).toHaveText('paused')
  const host = page.locator('xvp-player')
  await host.evaluate(({ player: { subtitles } }) => {
    subtitles.select(null)
    subtitles.setStyle({ size: 30 })
    subtitles.load('WEBVTT\n\n00:00.000 --> 00:20.000\nThey sleep, and\nthey dream')
    subtitles.loadSecond('WEBVTT\n\n00:00.000 --> 00:20.000\nSie schlafen\nund träumen')
  })
  const overlay = page.locator('[data-xvp-captions]')
  const lines = overlay.locator('span')
  await expect(lines).toHaveCount(2)
  for (const width of [320, 640, 320, 960]) {
    await host.evaluate(
      (element, w) =>
        Object.assign(element.style, { width: w + 'px', height: (w * 9) / 16 + 'px' }),
      width,
    )
    await expect
      .poll(() =>
        overlay.evaluate((box) => {
          const [a, b] = [...box.querySelectorAll('span')].map((e) => e.getBoundingClientRect())
          const area = box.getBoundingClientRect()
          return (
            b.top >= area.top &&
            b.bottom <= a.top &&
            a.bottom <= area.bottom - parseFloat(getComputedStyle(box).paddingBottom) + 0.5
          )
        }),
      )
      .toBe(true)
    if (width > 320) await expect(lines.first()).toHaveCSS('font-size', '30px')
  }
})

test('TTML and the embedded track settle together after paused seeks', async ({ page }) => {
  await page.goto('/')
  await page.locator('#stats').click()
  await expect(page.locator('#state')).toHaveText('paused')
  await expect(page.locator('#text-track option:checked')).toHaveText('English')
  const load = (text) => loadSubtitles(page, text)
  const cues = page.locator('[data-xvp-captions] span:visible')
  const english = 'Mum whistled three notes to call me home.'
  await load('<tt><body><p dur="1s">Opening</p><p begin="4.5s" end="8s">Next</p></body></tt>')
  await expect(cues).toHaveText(['Opening'])
  await page.keyboard.press('ArrowRight')
  await expect(cues).toHaveText([english, 'Next'])
  expect(await load('<!DOCTYPE tt><tt><body><p dur="10s">Unsafe</p></body></tt>')).toContain('TTML')
  await expect(cues).toHaveText([english, 'Next'])
  await page.keyboard.press('ArrowRight')
  await expect(cues).toHaveText(['Our house is under the waves now.'])
  await page.keyboard.press('ArrowLeft')
  await expect(cues).toHaveText([english, 'Next'])
  await expect(page.locator('#state')).toHaveText('paused')
})

test('TTML frame and tick offsets follow motion, clearing and paused seeks', async ({ page }) => {
  await page.goto('/')
  await page.locator('#stats').click()
  await expect(page.locator('#state')).toHaveText('paused')
  await page.locator('#text-track').selectOption('')
  const text = `<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttp="http://www.w3.org/ns/ttml#parameter"
      ttp:frameRate="30" ttp:frameRateMultiplier="1000 1001" ttp:subFrameRate="2" ttp:tickRate="90000">
    <body><div>
      <p dur="30f">Opening</p>
      <p begin="90090t" dur="30f">Second</p>
      <p begin="00:00:04:14.1" dur="90000t">Return</p>
    </div></body></tt>`
  const load = (xml) => loadSubtitles(page, xml)
  const overlay = page.locator('[data-xvp-captions]')
  await load(text)
  await expect(overlay).toHaveText('Opening')
  await page.keyboard.press('ArrowRight')
  await expect(overlay).toHaveText('Return')
  expect(await load(text.replace('14.1', '14.2'))).toContain('TTML')
  await expect(overlay).toHaveText('Return')
  await page.keyboard.press('ArrowLeft')
  await expect(overlay).toHaveText('Opening')
  await toggle(page)
  await expect(overlay).toHaveText('Second')
  await expect(overlay).toBeEmpty()
  await expect(page.locator('#state')).toHaveText('playing')
  // The pointer controls auto-hide during the two seconds of playback.
  await page.keyboard.press('Space')
  await expect(page.locator('#state')).toHaveText('paused')

  // Now use the same timeline alongside the built-in English track.
  await page.locator('#text-track').selectOption({ label: 'English' })
  await seek(page, 1.5)
  const cues = overlay.locator('span:visible')
  const english = 'Mum whistled three notes to call me home.'
  await expect(cues).toHaveText([english, 'Second'])
  for (const width of [1280, 889, 640, 391, 1280]) {
    await page.setViewportSize({ width, height: 720 })
    await expect
      .poll(() =>
        cues.evaluateAll((nodes) => {
          const [a, b] = nodes.map((node) => node.getBoundingClientRect())
          if (a && b && (a.bottom <= b.top || b.bottom <= a.top)) return true
          return nodes.map((node) => {
            const { top, bottom } = node.getBoundingClientRect()
            return [
              top,
              bottom,
              getComputedStyle(node).lineHeight,
              node.parentElement.style.cssText,
            ]
          })
        }),
      )
      .toBe(true)
  }
  await seek(page, 2.5)
  await expect(cues).toHaveText([english])
  await page.locator('#text-track').selectOption('')
  await expect(overlay).toBeEmpty()
  await seek(page, 1.5)
  await expect(cues).toHaveText(['Second'])
})

test('TTML keeps the authored ruby brackets across seeks', async ({ page }) => {
  await page.goto('/')
  await page.locator('#stats').click()
  await expect(page.locator('#state')).toHaveText('paused')
  await page.locator('#text-track').selectOption('')
  expect(await loadSubtitles(page, await readFile('testdata/Readings.ttml', 'utf8'))).toBe('')
  const overlay = page.locator('[data-xvp-captions]')
  await expect(overlay).toHaveText('🌅日【ひ】月(つき)')
  await seek(page, 2.5)
  await expect(overlay).toBeEmpty()
  await seek(page, 1)
  await expect(overlay.locator('b')).toHaveText('ひ')
  await expect(overlay).toHaveText('🌅日【ひ】月(つき)')
})

test('timed subtitles survive seeks and track replacement', async ({ page }) => {
  await page.goto('/')
  await page.locator('#stats').click()
  await expect(page.locator('#state')).toHaveText('paused')
  await page.locator('#text-track').selectOption('')
  const overlay = page.locator('[data-xvp-captions]')
  expect(await loadSubtitles(page, await readFile('testdata/Timed.ttml', 'utf8'))).toBe('')
  await expect(overlay).toHaveText('Seen')
  await seek(page, 1.5)
  await expect(overlay).toBeEmpty()
  await seek(page, 2.5)
  await expect(overlay).toHaveText('Seen')
  expect(await loadSubtitles(page, await readFile('testdata/Comments.vtt', 'utf8'))).toBe('')
  await seek(page, 1.5)
  await expect(overlay).toHaveText('Two')
  await seek(page, 0.5)
  await expect(overlay).toHaveText('One')
})

test('TTML named styles survive a rejected cycle and stop on replacement', async ({ page }) => {
  await page.goto('/')
  await page.locator('#stats').click()
  await expect(page.locator('#state')).toHaveText('paused')
  const text = `<tt xmlns="http://www.w3.org/ns/ttml" xmlns:s="http://www.w3.org/ns/ttml#styling">
    <head><styling>
      <style xml:id="first" style="base" s:fontStyle="italic"/>
      <style xml:id="base" s:textDecoration="underline lineThrough" s:fontWeight="bold"/>
    </styling></head>
    <body style="first" dur="4s"><p>🌊<span s:fontWeight="normal" s:textDecoration="noUnderline">B</span></p></body>
  </tt>`
  const load = (xml) => loadSubtitles(page, xml)
  const overlay = page.locator('[data-xvp-captions]')
  await load(text)
  await expect(overlay.locator('b i u s')).toHaveText('🌊')
  await expect(overlay.locator('span > i > s')).toHaveText('B')
  expect(await load(text.replace('style="base"', 'style="first"'))).toContain('TTML')
  await expect(overlay.locator('b i u s')).toHaveText('🌊')
  await load('<tt><body><p dur="1s">Plain</p></body></tt>')
  await expect(overlay).toHaveText('Plain')
  await expect(overlay.locator('b,i,u,s')).toHaveCount(0)
})

async function show(page, lines) {
  const cues = lines.map((line) => '00:00.000 --> 00:20.000 ' + line)
  expect(await loadSubtitles(page, ['WEBVTT', ...cues].join('\n\n'))).toBe('')
  const boxes = page.locator('[data-xvp-captions] span')
  await expect(boxes).toHaveCount(lines.length)
  return boxes
}

test('WebVTT separates distinct anchors inside a letterboxed picture while paused', async ({
  page,
}) => {
  const errors = []
  page.on('pageerror', (error) => errors.push(error.message))
  await page.goto('/')
  await page.locator('#stats').click()
  await expect(page.locator('#state')).toHaveText('paused')
  await page.locator('xvp-player').evaluate((player) => {
    Object.assign(player.style, { width: '100%', maxWidth: '720px', height: '500px' })
  })
  const boxes = await show(page, [
    'line:8% position:10%,line-left size:35%\nFirst',
    'line:9% position:11%,line-left size:35%\nSecond',
    'line:10% position:12%,line-left size:35%\nThird',
    'vertical:rl line:10% position:50% size:60%\n海',
    'vertical:rl line:11% position:50% size:60%\n星',
  ])
  for (const width of [1050, 460, 1100]) {
    await page.setViewportSize({ width, height: 760 })
    await expect
      .poll(() =>
        boxes.evaluateAll((elements) => {
          const plane = elements[0].parentElement.parentElement
          const picture = plane.getBoundingClientRect()
          if (picture.top <= plane.parentElement.getBoundingClientRect().top + 1) return 'no bars'
          const rects = elements.map((e) => e.getBoundingClientRect())
          if (
            Math.abs(rects[0].left - picture.left - 0.1 * picture.width) > 1 ||
            Math.abs(rects[0].top - picture.top - 0.08 * picture.height) > 1
          )
            return 'anchor'
          for (const [i, r] of rects.entries()) {
            if (
              r.left < picture.left - 1 ||
              r.right > picture.right + 1 ||
              r.top < picture.top - 1 ||
              r.bottom > picture.bottom + 1
            )
              return 'clipped'
            for (const other of rects.slice(0, i)) {
              if (
                r.left < other.right - 0.2 &&
                r.right > other.left + 0.2 &&
                r.top < other.bottom - 0.2 &&
                r.bottom > other.top + 0.2
              )
                return 'collision'
            }
          }
          return 'clear'
        }),
      )
      .toBe('clear')
  }
  const mixed = await show(page, ['line:80% position:50% size:50%\nAnother cue', '\nDialogue'])
  // Change the control inset without a clock tick. Dialogue takes precedence.
  await page.locator('[data-xvp-captions]').evaluate((overlay) => {
    const height = overlay.getBoundingClientRect().height
    const plane = overlay.querySelector('span').parentElement.parentElement.getBoundingClientRect()
    overlay.style.paddingBottom = (height - plane.height) / 2 + plane.height * 0.2 - 20 + 'px'
  })
  await expect
    .poll(() =>
      mixed.evaluateAll(([cue, dialogue]) => {
        const a = cue.getBoundingClientRect()
        const b = dialogue.getBoundingClientRect()
        return a.top >= b.bottom - 0.2 || a.bottom <= b.top + 0.2
      }),
    )
    .toBe(true)
  const rtl = await show(page, [
    'line:20% position:50%,center size:60% align:left\nمرحبا',
    'line:40% position:50%,center size:60% align:start\nمرحبا',
    'line:60% position:50%,center size:60% align:right\nمرحبا',
    'line:80% position:60% size:30% align:start\nمرحبا',
  ])
  const edges = await rtl.evaluateAll((elements) =>
    elements.map((element) => {
      const box = element.getBoundingClientRect()
      const range = document.createRange()
      range.selectNodeContents(element)
      const glyphs = range.getBoundingClientRect()
      return glyphs.left - box.left < box.right - glyphs.right ? 'left' : 'right'
    }),
  )
  expect(edges).toEqual(['left', 'right', 'right', 'right'])
  // A logical start aligns the right edge in Arabic. The explicit center
  // above stays centered even though the glyphs inside it align right.
  await expect
    .poll(() =>
      rtl.evaluateAll((elements) => {
        const picture = elements[0].parentElement.parentElement.getBoundingClientRect()
        const edge = (i) =>
          Math.round(
            ((elements[i].getBoundingClientRect().right - picture.left) * 100) / picture.width,
          )
        return [edge(1), edge(3)]
      }),
    )
    .toEqual([80, 60])
  expect(errors).toEqual([])
})

test('numbered WebVTT lines follow both block edges and the measured line height', async ({
  page,
}) => {
  await page.goto('/')
  await page.locator('#stats').click()
  await expect(page.locator('#state')).toHaveText('paused')
  const boxes = await show(page, [
    'line:0 size:30%\nFirst',
    'line:2 size:30%\nThird',
    'line:-2 size:30%\nPenultimate',
    'line:-1 size:30%\nLast',
    'vertical:rl line:1 size:30%\n星',
    'vertical:lr line:1 size:30%\n海',
  ])
  for (const width of [1050, 680]) {
    await page.setViewportSize({ width, height: 760 })
    await expect
      .poll(() =>
        boxes.evaluateAll((elements) => {
          const plane = elements[0].parentElement.parentElement.getBoundingClientRect()
          const [first, third, penultimate, last, right, left] = elements.map((e) =>
            e.getBoundingClientRect(),
          )
          const step = parseFloat(getComputedStyle(elements[0]).lineHeight)
          return Math.max(
            Math.abs(first.top - plane.top),
            Math.abs(third.top - plane.top - 2 * step),
            Math.abs(plane.bottom - penultimate.bottom - step),
            Math.abs(plane.bottom - last.bottom),
            Math.abs(plane.right - right.right - step),
            Math.abs(left.left - plane.left - step),
          )
        }),
      )
      .toBeLessThan(1.1)
  }
})

test('TTML regions follow the fitted picture, alignment and replacement', async ({ page }) => {
  await page.goto('/')
  await page.locator('#stats').click()
  await expect(page.locator('#state')).toHaveText('paused')
  await page.locator('#text-track').selectOption('')
  await page.locator('xvp-player').evaluate((player) => {
    Object.assign(player.style, { width: '100%', maxWidth: '720px', height: '500px' })
  })
  const load = (text) => loadSubtitles(page, text)
  const xml = `<tt xmlns="http://www.w3.org/ns/ttml" xmlns:s="http://www.w3.org/ns/ttml#styling">
    <head><styling>
      <style xml:id="base" s:origin="10% 12%" s:extent="70% 20%" s:textAlign="right"/>
      <style xml:id="center" style="base" s:origin="15% 40%" s:displayAlign="center"/>
    </styling><layout>
      <region xml:id="top" style="base"/>
      <region xml:id="middle" style="center"/>
      <region xml:id="lower" style="base" s:origin="20% 65%" s:displayAlign="after"/>
    </layout></head>
    <body dur="8s" region="top"><p>North</p><div region="middle" s:textAlign="left">
      <p>Middle</p><p region="lower" s:textAlign="center">South</p>
    </div></body></tt>`
  await load(xml)
  const overlay = page.locator('[data-xvp-captions]')
  const boxes = overlay.locator('span:visible')
  await expect(boxes).toHaveText(['North', 'Middle', 'South'])
  for (const width of [1050, 460, 1100]) {
    await page.setViewportSize({ width, height: 760 })
    await expect
      .poll(() =>
        boxes.evaluateAll((elements) => {
          const plane = elements[0]?.parentElement.parentElement
          if (!plane || !plane.style.containerType) return 'no plane'
          const picture = plane.getBoundingClientRect()
          if (picture.top <= plane.parentElement.getBoundingClientRect().top + 1) return 'no bars'
          return elements.map((box, i) => {
            const rect = box.getBoundingClientRect()
            const x = (rect.left - picture.left) / picture.width
            const y = (rect.top - picture.top + (rect.height * i) / 2) / picture.height
            const w = rect.width / picture.width
            return [
              Math.round(100 * x),
              Math.round(100 * y),
              Math.round(100 * w),
              box.style.textAlign,
            ]
          })
        }),
      )
      .toEqual([
        [10, 12, 70, 'right'],
        [15, 50, 70, 'left'],
        [20, 85, 70, 'center'],
      ])
  }
  await page.keyboard.press('ArrowRight')
  await expect(boxes).toHaveText(['North', 'Middle', 'South'])
  expect(await load(xml.replace('xml:id="lower"', 'xml:id="top"'))).toContain('TTML')
  await expect(boxes).toHaveText(['North', 'Middle', 'South'])
  await load(xml.replace('70% 20%', '700px 200px'))
  await expect(overlay.locator(':scope > span')).toHaveText(['North', 'Middle', 'South'])
  await page.keyboard.press('ArrowRight')
  await expect(overlay).toBeEmpty()
})
