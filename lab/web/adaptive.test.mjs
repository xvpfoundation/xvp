import { execFileSync } from 'node:child_process'
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { chromium, findParts } from './browsers.mjs'
import { serve } from '../shared/server.mjs'

// A seek probe can jump over a small hole at a rendition boundary. Exercise
// continuous playback across the whole clip and the replay path separately.
test('HLS switches resolution without a gap and replays after the final fragment', async (t) => {
  const { base, server } = await serve()
  t.after(() => {
    server.close()
    server.closeAllConnections()
  })
  const browser = await chromium.launch({ channel: 'chrome' })
  t.after(() => browser.close())
  const page = await browser.newPage()
  await findParts(page)
  const requests = []
  page.on('request', (req) => requests.push(new URL(req.url()).pathname))
  await page.goto(base + '/player')
  await page.locator('#stats').click()
  await page.locator('#state').filter({ hasText: 'paused' }).waitFor({ timeout: 8000 })
  await page.locator('#url-open').click()
  await page.locator('#url').fill(base + '/media/adaptive.m3u8')
  await page.getByRole('button', { name: 'Load video' }).click()
  await page.locator('video').waitFor()
  await page.locator('#video-track').selectOption('1', { timeout: 8000 })
  await page.locator('#video-track[aria-busy=false]').waitFor()
  assert.equal(await page.locator('#video-track').inputValue(), '1')
  await page.locator('#video-track').selectOption('')
  await page.locator('#play').click({ timeout: 8000 })
  await page.waitForFunction(() => window.part('video').videoWidth === 1280, null, {
    timeout: 8000,
  })
  await page.locator('#state').filter({ hasText: 'ended' }).waitFor({ timeout: 8000 })
  assert.ok(requests.includes('/media/low0.ts'))
  assert.ok(requests.some((path) => /^\/media\/high\d+\.ts$/.test(path)))
  await page.locator('#play').click()
  await page.waitForFunction(
    () => {
      const video = window.part('video')
      return !video.paused && video.currentTime > 0.1 && video.currentTime < 2
    },
    null,
    { timeout: 4000 },
  )
})

test('one HLS worker remuxes AVC and AAC without FFmpeg and closes on replacement', async (t) => {
  const { base, server } = await serve()
  t.after(() => {
    server.close()
    server.closeAllConnections()
  })
  const browser = await chromium.launch({ channel: 'chrome' })
  t.after(() => browser.close())
  const page = await browser.newPage()
  await findParts(page)
  await page.goto(base + '/player')
  await page.locator('#stats').click()
  await page.locator('#state').filter({ hasText: 'paused' }).waitFor({ timeout: 8000 })
  const workers = []
  const modules = []
  page.on('worker', (worker) => workers.push(worker))
  page.on('request', (req) => {
    if (req.url().endsWith('.wasm')) modules.push(new URL(req.url()).pathname)
  })
  await page.locator('#url-open').click()
  await page.locator('#url').fill(base + '/media/low.m3u8')
  await page.getByRole('button', { name: 'Load video' }).click()
  await page.waitForFunction(
    () => {
      const video = window.part('video')
      return video?.buffered.length && video.buffered.end(0) > 5.5
    },
    null,
    { timeout: 8000 },
  )
  assert.equal(workers.length, 1)
  assert.ok(page.workers().includes(workers[0]))
  // The host gives the worker its compiled Rust module. No second engine
  // download and no decoder download should be necessary for this playlist.
  assert.deepEqual(modules, [])
  await page.locator('#sample').click()
  await page.locator('#state').filter({ hasText: 'paused' }).waitFor({ timeout: 5000 })
  assert.ok(!page.workers().includes(workers[0]))
})

async function livePlayer(t, name, setup) {
  const { base, server } = await serve()
  // Dispose in reverse order. A live playlist can refresh as assertions
  // finish, so keep the origin alive until route.fetch calls return.
  const cleanup = new AsyncDisposableStack()
  t.after(() => cleanup.disposeAsync())
  cleanup.defer(() => {
    server.close()
    server.closeAllConnections()
  })
  const browser = await chromium.launch({ channel: 'chrome' })
  cleanup.defer(() => browser.close())
  const page = await browser.newPage()
  await findParts(page)
  cleanup.defer(() => page.unrouteAll({ behavior: 'wait' }))
  const requests = []
  page.on('request', (req) => requests.push(new URL(req.url()).pathname))
  await setup(page, base)
  await page.goto(base + '/player')
  await page.locator('#stats').click()
  await page.locator('#state').filter({ hasText: 'paused' }).waitFor({ timeout: 8000 })
  await page.locator('#url-open').click()
  await page.locator('#url').fill(base + '/media/' + name)
  await page.getByRole('button', { name: 'Load video' }).click()
  await page.locator('video').waitFor({ timeout: 8000 })
  // A DVR window can start well before the initial playhead. Exercise the
  // same elapsed playback time even when the stream joins at a nonzero time.
  await page.waitForFunction(() => window.part('video').readyState >= 2, null, {
    timeout: 8000,
  })
  const join = await page.locator('video').evaluate((video) => video.currentTime)
  await page.locator('#play').click({ timeout: 8000 })
  await page.waitForFunction((target) => window.part('video').currentTime > target, join + 3, {
    timeout: 8500,
  })
  return { page, requests, join }
}

test('DASH goes on from the end, and keeps the last of several seeks', async (t) => {
  const { page } = await livePlayer(t, 'vod.mpd', async () => {})
  const surface = page.locator('video')
  const seek = (targets) =>
    page.locator('#seek').evaluate((input, all) => {
      for (const target of all) {
        input.valueAsNumber = target
        input.dispatchEvent(new Event('input'))
        input.dispatchEvent(new Event('change'))
      }
    }, targets)
  await page.locator('#state').filter({ hasText: 'ended' }).waitFor({ timeout: 6000 })
  await seek([5, 4, 1])
  await page.waitForFunction(
    () => {
      const video = window.part('video')
      return !video.paused && !video.seeking && video.currentTime > 1.2 && video.currentTime < 3
    },
    null,
    { timeout: 3000 },
  )
  await surface.evaluate((video) => video.pause())
  await page.locator('#state').filter({ hasText: 'paused' }).waitFor({ timeout: 2000 })
  await seek([2, 4, 1, 5, 2.5])
  await page.waitForFunction(
    () => {
      const video = window.part('video')
      return video.paused && !video.seeking && Math.abs(video.currentTime - 2.5) < 0.05
    },
    null,
    { timeout: 3000 },
  )
  assert.equal(await page.locator('#state').textContent(), 'paused')
  await page.locator('#play').click()
  await page.waitForFunction(() => window.part('video').currentTime > 2.7, null, {
    timeout: 2000,
  })
  assert.ok(await surface.evaluate((v) => !v.paused))
})

test('live DASH plays through consecutive periods published six seconds apart', async (t) => {
  const { page: player, join } = await livePlayer(t, 'dvr.mpd', async (page, base) => {
    let epoch
    await page.route('**/media/dvr.mpd', async (route) => {
      epoch ??= Date.now()
      await route.continue({ url: base + '/media/dvr.mpd?epoch=' + epoch })
    })
    await page.addInitScript(() => {
      window.rebuffers = []
      document.addEventListener(
        'waiting',
        ({ target }) => {
          if (target instanceof HTMLVideoElement && target.currentTime > 0.5)
            window.rebuffers.push(target.currentTime)
        },
        true,
      )
    })
  })
  const initial = await player.locator('video').elementHandle()
  await player.waitForFunction(
    ({ video, target }) => {
      if (!video.isConnected) throw Error('DASH reconnected during continuous playback')
      return video.currentTime > target
    },
    { video: initial, target: join + 13 },
    { timeout: 15000 },
  )
  assert.deepEqual(await player.evaluate(() => window.rebuffers), [])
  await player.locator('#surface').click({ timeout: 3000 })
  await player.locator('#state').filter({ hasText: 'paused' }).waitFor({ timeout: 2000 })
  const headroom = await player.evaluate(() => {
    document.querySelector('xvp-player').player.goLive()
    const video = window.part('video')
    return video.buffered.end(video.buffered.length - 1) - video.currentTime
  })
  assert.ok(Math.abs(headroom - 6.5) < 0.1, 'Expected one period and one reload of headroom')
})

test('live DASH keeps its buffers through transient manifest and fragment failures', async (t) => {
  const { page: player, join } = await livePlayer(t, 'dvr.mpd', async (page, base) => {
    let epoch
    await page.route('**/media/dvr.mpd', async (route) => {
      epoch ??= Date.now()
      await route.continue({ url: base + '/media/dvr.mpd?epoch=' + epoch })
    })
  })
  const original = await player.locator('video').elementHandle()
  let polls = 0
  let resets = 0
  await player.route('**/media/dvr.mpd', (route) => {
    if (++polls === 1) return route.fulfill({ status: 503 })
    return route.fallback()
  })
  await player.route('**/media/abr-*.m4s', (route) => {
    if (resets < 2) {
      resets++
      return route.abort('connectionreset')
    }
    return route.continue()
  })
  await player.waitForFunction(
    ({ video, target }) => {
      if (!video.isConnected) throw Error('A temporary failure replaced the video element')
      return video.currentTime > target
    },
    { video: original, target: join + 10 },
    { timeout: 10000 },
  )
  assert.ok(polls >= 2)
  assert.equal(resets, 2)
  assert.equal(await player.locator('#retries').textContent(), '0')
})

test('a live DASH pause longer than the window plays what is here and joins the new one', async (t) => {
  let skipped = 0
  let polls = 0
  const { page: player } = await livePlayer(t, 'dvr.mpd', async (page, base) => {
    await page.route('**/media/dvr.mpd', (route) => {
      polls++
      return route.continue({ url: base + '/media/dvr.mpd?epoch=' + (Date.now() - skipped) })
    })
  })
  await player.locator('#surface').click({ timeout: 3000 })
  await player.locator('#state').filter({ hasText: 'paused' }).waitFor({ timeout: 2000 })
  const original = await player.locator('video').elementHandle()
  const { position, end } = await original.evaluate((video) => ({
    position: video.currentTime,
    end: video.buffered.end(0),
  }))
  // Five new periods put every previously advertised interval outside the DVR window.
  skipped = 30000
  polls = 0
  for (let waited = 0; polls < 2 && waited < 5000; waited += 50) await player.waitForTimeout(50)
  assert.ok(polls > 1)
  assert.equal(await original.evaluate((video) => video.currentTime), position)
  // Nothing that is here gets lost, and nothing far ahead is loaded for later.
  assert.ok((await original.evaluate((video) => video.buffered.end(0))) >= end)
  await player.locator('#play').click()
  const passes = (time) =>
    player.waitForFunction(
      ({ video, target }) => video.currentTime > target,
      { video: original, target: time },
      { timeout: 9000 },
    )
  await passes(end - 0.3)
  await passes(end + 10)
  assert.equal(await player.locator('#retries').textContent(), '0')
})

test('dynamic DASH refreshes both tracks without repeating fragments', async (t) => {
  let polls = 0
  const { requests } = await livePlayer(t, 'rolling.mpd', async (page, base) => {
    const xml = (await (await fetch(base + '/media/vod.mpd')).text()).replace(
      'type="static"',
      'type="dynamic" minimumUpdatePeriod="PT0.25S"',
    )
    await page.route('**/rolling.mpd', (route) =>
      route.fulfill({
        contentType: 'application/dash+xml',
        body: ++polls === 1 ? xml.replace(/<S d="\d+"[^>]*\/>/g, '') : xml,
      }),
    )
  })
  assert.ok(polls > 1)
  for (const track of [0, 1]) {
    for (const n of [1, 2])
      assert.equal(
        requests.filter((url) => url.endsWith('chunk-stream' + track + '-0000' + n + '.m4s'))
          .length,
        1,
      )
  }
})

test('live HLS switches at the next aligned sequence', async (t) => {
  const { page, requests } = await livePlayer(t, 'adaptive.m3u8', async (tab) => {
    await tab.route(/\/(low|high)\.m3u8$/, async (route) => {
      const response = await route.fetch()
      await route.fulfill({
        response,
        body: (await response.text())
          .replace('#EXT-X-ENDLIST', '')
          .replace('#EXT-X-PLAYLIST-TYPE:VOD', ''),
      })
    })
  })
  assert.ok(requests.includes('/media/low0.ts'))
  // The stream never grows, so the newest of its three segments is the first to follow one.
  assert.ok(requests.includes('/media/high2.ts'))
  assert.ok(!requests.includes('/media/low2.ts'))
  const width = () => page.locator('video').evaluate((video) => video.videoWidth)
  for (let waited = 0; (await width()) < 1280 && waited < 8000; waited += 100)
    await page.waitForTimeout(100)
  assert.equal(await width(), 1280)
})

test('LL-HLS consumes half-second parts across blocking reloads before a parent exists', async (t) => {
  const bytes = execFileSync('ffmpeg', [
    '-loglevel',
    'error',
    '-f',
    'lavfi',
    '-i',
    'testsrc2=size=160x90:rate=24',
    '-t',
    '5',
    '-an',
    '-c:v',
    'libx264',
    '-bf',
    '0',
    '-g',
    '12',
    '-movflags',
    '+empty_moov+default_base_moof+frag_keyframe',
    '-f',
    'mp4',
    'pipe:1',
  ])
  const starts = []
  for (let offset = 0; offset < bytes.length;) {
    const size = bytes.readUInt32BE(offset)
    assert.ok(size >= 8)
    if (bytes.toString('ascii', offset + 4, offset + 8) === 'moof') starts.push(offset)
    offset += size
  }
  const polls = []
  const { requests } = await livePlayer(t, 'parts.m3u8', async (page) => {
    await page.route('**/part-init.mp4', (route) =>
      route.fulfill({ body: bytes.subarray(0, starts[0]) }),
    )
    await page.route(/\/part-\d+\.m4s$/, (route) => {
      const n = Number(/part-(\d+)/.exec(route.request().url())[1])
      return route.fulfill({ body: bytes.subarray(starts[n], starts[n + 1]) })
    })
    await page.route('**/parts.m3u8*', (route) => {
      const query = new URL(route.request().url()).searchParams
      polls.push([query.get('_HLS_msn'), query.get('_HLS_part')])
      const count = Math.min(10, polls.length + 1)
      const parts = Array.from(
        { length: count },
        (_, i) =>
          '#EXT-X-PART:DURATION=0.5,INDEPENDENT=YES,URI="part-' +
          i +
          '.m4s"' +
          (i % 4 === 3 ? '\n#EXTINF:2,\nparent.m4s' : ''),
      )
      return route.fulfill({
        contentType: 'application/vnd.apple.mpegurl',
        body: [
          '#EXTM3U',
          '#EXT-X-TARGETDURATION:2',
          '#EXT-X-SERVER-CONTROL:CAN-BLOCK-RELOAD=YES,PART-HOLD-BACK=1.5',
          '#EXT-X-PART-INF:PART-TARGET=0.5',
          '#EXT-X-MAP:URI="part-init.mp4"',
          ...parts,
        ].join('\n'),
      })
    })
  })
  assert.deepEqual(polls[1], ['0', '2'])
  assert.deepEqual(polls[3], ['1', '0'])
  assert.ok(!requests.includes('/media/parent.m4s'))
  for (let n = 0; n < 8; n++)
    assert.equal(requests.filter((url) => url.endsWith('part-' + n + '.m4s')).length, 1)
})

test('DASH reads sidx ranges and resets the media clock across consecutive periods', async (t) => {
  const ranges = []
  const { page: playerPage } = await livePlayer(t, 'periods.mpd', async (page, base) => {
    const segment = 'chunk-stream0-00001.m4s'
    const bytes = Buffer.from(await (await fetch(base + '/media/' + segment)).arrayBuffer())
    const first = bytes.indexOf('sidx') - 4
    assert.ok(first >= 0)
    const last = first + bytes.readUInt32BE(first) - 1
    const period = `<Period duration="PT2S"><AdaptationSet mimeType="video/mp4" codecs="avc1.640015"><Representation bandwidth="186211"><BaseURL>${segment}</BaseURL><SegmentBase indexRange="${first}-${last}"><Initialization sourceURL="init-stream0.m4s"/></SegmentBase></Representation></AdaptationSet></Period>`
    await page.route('**/periods.mpd', (route) =>
      route.fulfill({
        contentType: 'application/dash+xml',
        body: '<MPD mediaPresentationDuration="PT4S">' + period + period + '</MPD>',
      }),
    )
    page.on('request', (req) => {
      if (req.url().endsWith(segment)) ranges.push(req.headers().range)
    })
  })
  assert.equal(ranges.length, 4)
  assert.ok(ranges.every((range) => range?.startsWith('bytes=')))
  assert.equal(new Set(ranges).size, 2)
  assert.ok(
    await playerPage
      .locator('video')
      .evaluate((video) => video.getVideoPlaybackQuality().totalVideoFrames > 55),
  )
})

test('DASH keeps a common quality through a period with fewer video renditions', async (t) => {
  const { page, requests } = await livePlayer(t, 'changed.mpd', async () => {})
  const video = await page.locator('video').elementHandle()
  await page.waitForFunction((v) => v.currentTime > 7 && v.videoWidth === 256, video, {
    timeout: 6500,
  })
  assert.equal(await page.locator('#retries').textContent(), '0')
  assert.ok(requests.filter((path) => path.endsWith('abr-0-init.m4s')).length >= 2)
  assert.ok(!requests.some((path) => path.includes('abr-1-')))
})

for (const format of ['hls', 'dash']) {
  test(format + ' seeks into server history and returns to live while paused', async (t) => {
    const name = format === 'hls' ? 'archive.m3u8' : 'archive.mpd'
    const { page, requests } = await livePlayer(t, name, async (player, base) => {
      await player.route('**/media/' + name, async (route) => {
        if (format === 'hls') {
          const segments = Array.from(
            { length: 24 },
            (_, i) =>
              (i && i % 3 === 0 ? '#EXT-X-DISCONTINUITY\n' : '') +
              '#EXTINF:2,\n/vod' +
              (i % 3) +
              '.ts\n',
          )
          return route.fulfill({
            contentType: 'application/vnd.apple.mpegurl',
            body: '#EXTM3U\n#EXT-X-TARGETDURATION:2\n' + segments.join(''),
          })
        }
        const response = await route.fetch({ url: base + '/media/dvr.mpd' })
        const [period] = (await response.text()).match(/<Period [\s\S]*?<\/Period>/)
        const periods = Array.from({ length: 8 }, (_, i) =>
          period.replace(/start="PT\d+S"/, 'start="PT' + (i * 6 + 60) + 'S"'),
        )
        return route.fulfill({
          contentType: 'application/dash+xml',
          body:
            '<MPD type="dynamic" minimumUpdatePeriod="PT1S" timeShiftBufferDepth="PT48S" suggestedPresentationDelay="PT3S">' +
            periods.join('') +
            '</MPD>',
        })
      })
    })
    await page.locator('#state').filter({ hasText: 'playing' }).waitFor({ timeout: 5000 })
    await page.locator('#surface').click()
    await page.locator('#state').filter({ hasText: 'paused' }).waitFor({ timeout: 3000 })
    const video = await page.locator('video').elementHandle()
    const player = page.locator('xvp-player')
    const seek = (seconds) => player.evaluate((element, to) => element.player.seek(to), seconds)
    assert.ok(await video.evaluate((v) => v.buffered.start(0) > 30), 'Loaded history on startup')
    const reach = await player.evaluate((element) => element.player.playback.liveWindow)
    assert.ok(reach.end - reach.start > 47)
    const transfers = () => requests.filter((path) => /\.(ts|m4s)$/.test(path)).length
    const before = transfers()
    await seek(3)
    await page.waitForFunction(
      (v) =>
        v.isConnected &&
        v.paused &&
        !v.seeking &&
        v.readyState >= 2 &&
        Math.abs(v.currentTime - 3) < 0.1,
      video,
      { timeout: 6000 },
    )
    assert.ok(transfers() > before)
    await page.waitForFunction((v) => v.buffered.length && v.buffered.end(0) > 10, video, {
      timeout: 5000,
    })
    await seek(9)
    await page.locator('#instant-replay:enabled').click({ timeout: 4000 })
    await page.waitForFunction(
      (v) => v.paused && !v.seeking && v.readyState >= 2 && Math.abs(v.currentTime - 4) < 0.1,
      video,
      { timeout: 4000 },
    )
    // The button would also play.
    assert.ok(await player.evaluate((element) => element.player.goLive()))
    await page.waitForFunction(
      (v) => v.isConnected && v.paused && !v.seeking && v.readyState >= 2 && v.currentTime > 40,
      video,
      { timeout: 6000 },
    )
    assert.equal(await page.locator('#retries').textContent(), '0')
    const from = await video.evaluate((v) => v.currentTime)
    await page.locator('#play').click()
    await page.waitForFunction(
      ({ v, start }) => v.currentTime > start + 0.3 && !v.paused,
      { v: video, start: from },
      { timeout: 4000 },
    )
  })
}
