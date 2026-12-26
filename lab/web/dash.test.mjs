import assert from 'node:assert/strict'
import { test } from 'node:test'
import { chromium, findParts, firefox, webkit } from './browsers.mjs'
import { serve } from '../shared/server.mjs'

async function getMedia(base, name) {
  const response = await fetch(base + '/media/' + name)
  assert.equal(response.status, 200)
  return Buffer.from(await response.arrayBuffer())
}

// Each fragment keeps its own sidx and two seconds of video. Address all
// four ranges through the representation's BaseURL and inherited URLs.
async function listedFile(base) {
  const chunks = [await getMedia(base, 'init-stream0.m4s')]
  for (const n of [1, 2, 3]) chunks.push(await getMedia(base, `chunk-stream0-0000${n}.m4s`))
  let end = 0
  const ranges = chunks.map((chunk) => {
    const start = end
    end += chunk.length
    return `${start}-${end - 1}`
  })
  const manifest = `<MPD mediaPresentationDuration="PT6S">
    <Period><AdaptationSet mimeType="video/mp4" codecs="avc1.640015">
      <SegmentList timescale="16000">
        <Initialization range="${ranges[0]}"/>
        <SegmentTimeline><S t="0" d="32000" r="2"/></SegmentTimeline>
        ${ranges
          .slice(1)
          .map((range) => `<SegmentURL mediaRange="${range}"/>`)
          .join('')}
      </SegmentList>
      <Representation bandwidth="544709" height="270">
        <BaseURL>nested.mp4?token=fixture</BaseURL>
        <SegmentList startNumber="11"/>
      </Representation>
    </AdaptationSet></Period>
  </MPD>`
  return {
    file: Buffer.concat(chunks),
    manifest,
    expected: ranges.map((range) => 'bytes=' + range),
  }
}

// Preserve FFmpeg's indexes, fragment timestamps and coded pictures. Only the
// parent sidx is new. Its sizes span each child followed by its media bytes.
async function hierarchicalFile(base) {
  const init = await getMedia(base, 'init-stream0.m4s')
  const children = []
  for (const n of [1, 2]) {
    const fragment = await getMedia(base, `chunk-stream0-0000${n}.m4s`)
    const offset = fragment.indexOf('sidx') - 4
    assert.ok(offset >= 0)
    children.push(fragment.subarray(offset))
  }
  const root = Buffer.alloc(56)
  root.writeUInt32BE(root.length)
  root.write('sidx', 4)
  children[0].copy(root, 12, 12, 20) // reference ID and timescale
  root.writeUInt16BE(children.length, 30)
  const first = init.length
  const last = first + root.length - 1
  const requests = [[first, last]]
  const media = []
  let start = last + 1
  for (const [i, child] of children.entries()) {
    const length = child.readUInt32BE(0)
    assert.ok(length === 52 || length === 44)
    assert.equal(child.readUInt32BE(length - 12), child.length - length)
    root.writeUInt32BE(0x80000000 + child.length, 32 + i * 12)
    child.copy(root, 36 + i * 12, length - 8, length)
    requests.push([start, start + 43])
    if (length > 44) requests.push([start + 44, start + length - 1])
    media.push([start + length, start + child.length - 1])
    start += child.length
  }
  const manifest = `<MPD mediaPresentationDuration="PT6S">
    <Period duration="PT2S"><AdaptationSet mimeType="video/mp4">
      <SegmentTemplate duration="2" initialization="abr-$RepresentationID$-init.m4s" media="abr-$RepresentationID$-$Number$.m4s"/>
      <Representation id="0" codecs="avc1.64000c" bandwidth="120000" height="144"/>
      <Representation id="1" codecs="avc1.640015" bandwidth="600000" height="270"/>
    </AdaptationSet></Period>
    <Period duration="PT4S"><AdaptationSet mimeType="video/mp4" codecs="avc1.640015">
      <Representation bandwidth="186211" height="270">
        <BaseURL>nested.mp4?token=fixture</BaseURL>
        <SegmentBase indexRange="${first}-${last}"><Initialization range="0-${first - 1}"/></SegmentBase>
      </Representation>
    </AdaptationSet></Period>
  </MPD>`
  return {
    file: Buffer.concat([init, root, ...children]),
    manifest,
    expected: [...requests, [0, first - 1], ...media].map(([a, b]) => `bytes=${a}-${b}`),
  }
}

async function openDash(t, fixture, width) {
  const { base, server } = await serve()
  t.after(() => {
    server.close()
    server.closeAllConnections()
  })
  const { file, manifest, expected } = await fixture(base)
  const name = process.env.XVP_DASH_BROWSER ?? 'chrome'
  const browser = await { chrome: chromium, firefox, webkit }[name].launch(
    name === 'chrome' ? { channel: 'chrome' } : {},
  )
  t.after(() => browser.close())
  const page = await browser.newPage()
  await findParts(page)
  const ranges = []
  await page.route('**/nested.mpd', (route) =>
    route.fulfill({ contentType: 'application/dash+xml', body: manifest }),
  )
  await page.route('**/nested.mp4*', async (route) => {
    const request = route.request()
    assert.equal(new URL(request.url()).search, '?token=fixture')
    const range = request.headers().range
    ranges.push(range)
    const [, first, last] = /^bytes=(\d+)-(\d+)$/.exec(range)
    await route.fulfill({
      status: 206,
      headers: { 'Content-Range': `bytes ${first}-${last}/${file.length}` },
      contentType: 'video/mp4',
      body: file.subarray(Number(first), Number(last) + 1),
    })
  })
  await page.goto(base + '/player')
  await page.locator('#stats').click()
  await page.locator('#state').filter({ hasText: 'paused' }).waitFor({ timeout: 10000 })
  await page.locator('#url-open').click()
  await page.locator('#url').fill(base + '/media/nested.mpd')
  await page.getByRole('button', { name: 'Load video' }).click()
  await page.waitForFunction((w) => window.part('video')?.videoWidth === w, width, {
    timeout: 10000,
  })
  return { page, ranges, expected }
}

test('DASH switches disjoint ladders and plays two nested sidx subsegments', async (t) => {
  const { page, ranges, expected } = await openDash(t, hierarchicalFile, 256)
  await page.locator('#play').click()
  await page.waitForFunction(
    () => {
      const video = window.part('video')
      return video.videoWidth === 480 && video.currentTime > 5.5
    },
    null,
    { timeout: 12000 },
  )
  assert.equal(await page.locator('#retries').textContent(), '0')
  assert.deepEqual(ranges, expected)
})

test('DASH keeps inherited byte ranges and paints motion in every listed interval', async (t) => {
  const { page, ranges, expected } = await openDash(t, listedFile, 480)
  await page.evaluate(() => {
    const video = window.part('video')
    const canvas = document.createElement('canvas')
    canvas.width = 16
    canvas.height = 9
    const ctx = canvas.getContext('2d', { willReadFrequently: true })
    const frames = [new Set(), new Set(), new Set()]
    window.intervalMotion = () => frames.map((f) => f.size)
    const observe = (_, frame) => {
      const interval = Math.floor(frame.mediaTime / 2)
      if (interval >= 0 && interval < frames.length) {
        ctx.drawImage(video, 0, 0, 16, 9)
        frames[interval].add(ctx.getImageData(0, 0, 16, 9).data.join(','))
      }
      if (!video.ended) video.requestVideoFrameCallback(observe)
    }
    video.requestVideoFrameCallback(observe)
  })
  await page.locator('#play').click()
  await page.locator('#state').filter({ hasText: 'ended' }).waitFor({ timeout: 12000 })
  const motion = await page.evaluate(() => window.intervalMotion())
  t.diagnostic('Distinct video samples per listed fragment ' + motion.join(', '))
  assert.ok(motion.every((count) => count >= 12))
  assert.equal(await page.locator('#retries').textContent(), '0')
  assert.deepEqual(ranges, expected)
})

test('DASH reinitializes at a new period even when the file and ranges repeat', async (t) => {
  async function repeated(base) {
    const init = await getMedia(base, 'init-stream0.m4s')
    const segment = await getMedia(base, 'chunk-stream0-00001.m4s')
    const file = Buffer.concat([init, segment])
    const header = `0-${init.length - 1}`
    const range = `${init.length}-${file.length - 1}`
    const period = `<Period duration="PT2S">
      <AdaptationSet mimeType="video/mp4" codecs="avc1.640015">
        <Representation bandwidth="544709" height="270">
          <BaseURL>nested.mp4?token=fixture</BaseURL>
          <SegmentList duration="2">
            <Initialization range="${header}"/>
            <SegmentURL mediaRange="${range}"/>
          </SegmentList>
        </Representation>
      </AdaptationSet>
    </Period>`
    return {
      file,
      manifest: `<MPD mediaPresentationDuration="PT4S">${period}${period}</MPD>`,
      expected: [header, range, header, range].map((value) => 'bytes=' + value),
    }
  }
  const { page, ranges, expected } = await openDash(t, repeated, 480)
  await page.locator('#play').click()
  await page.locator('#state').filter({ hasText: 'ended' }).waitFor({ timeout: 10000 })
  assert.ok(await page.locator('video').evaluate((video) => video.currentTime > 3.9))
  assert.equal(await page.locator('#retries').textContent(), '0')
  assert.deepEqual(ranges, expected)
})
