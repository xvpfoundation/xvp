import { execFileSync } from 'node:child_process'
import { readdirSync, readFileSync } from 'node:fs'
import { extname, join } from 'node:path'
import { Readable, pipeline } from 'node:stream'
import { streamRoutes } from '../../../lab/shared/streams.mjs'
import { ask, expect, loaded, seek, test, toggle } from './browser.mjs'
import { radioSuite } from './test-radio.mjs'
import { origin } from './origin.mjs'

let host
test.beforeEach(async ({ page }) => {
  host = await origin()
  await page.goto('/')
  await page.locator('#stats').click()
  await expect(page.locator('#state')).toHaveText('paused')
})
test.afterEach(() => {
  host?.close()
  host = undefined
})

async function open(page, path, protocol = 'auto') {
  await page.getByRole('button', { name: 'Open URL' }).click()
  await page.locator('#url').fill(host.url + path)
  await page.locator('#protocol').selectOption(protocol)
  await page.getByRole('button', { name: 'Load video' }).click()
  await expect(page.locator('#name')).toHaveText(new URL(host.url).host)
}
test('reads remote ranges, seeks and keeps signed links out of the title', async ({ page }) => {
  await open(page, '/movie.mp4?token=private')
  await expect(page.locator('#state')).toHaveText('paused')
  await expect(page.locator('#format')).toContainText('H.264')
  expect(await page.title()).not.toContain('private')
  await expect(page.locator('#url')).toHaveValue('')
  await page.keyboard.press('ArrowRight')
  await expect(page.locator('#current')).toHaveText('0:05')
  await expect(page.locator('#state')).toHaveText('paused')
  await toggle(page)
  await expect(page.locator('#current')).toHaveText('0:06')
  expect(host.requests.filter((r) => r.method === 'HEAD')).toHaveLength(1)
  const reads = host.requests.filter((r) => r.method === 'GET')
  expect(reads.every((r) => r.range)).toBe(true)
  expect(reads.some((r) => /^bytes=[1-9]/.test(r.range))).toBe(true)
})
test('a range response with a total size works without HEAD', async ({ page }) => {
  await open(page, '/exposed.mp4')
  await expect(page.locator('#state')).toHaveText('paused')
  await page.keyboard.press('ArrowRight')
  await expect(page.locator('#current')).toHaveText('0:05')
  await expect(page.locator('#state')).toHaveText('paused')
  expect(host.requests.every(({ method, range }) => method === 'GET' && range)).toBe(true)
})

/** Serve the film, and behind it a box of `rest` bytes with nothing in it. */
function serveLong(path, rest) {
  const box = Buffer.alloc(8)
  box.writeUInt32BE(rest)
  box.write('free', 4)
  const film = Buffer.concat([readFileSync('samples/night-signal.mp4'), box])
  const size = film.length - box.length + rest
  const traffic = { sent: 0, answers: 0 }
  function* bytes(from, end) {
    for (let at = from; at <= end; at += 65536) {
      const part = Buffer.alloc(Math.min(65536, end + 1 - at))
      if (at < film.length) film.copy(part, 0, at)
      traffic.sent += part.length
      yield part
    }
  }
  host.routes.set(path, (req, res) => {
    const [, from, to] = /^bytes=(\d+)-(\d*)$/.exec(req.headers.range)
    const end = Math.min(Number(to || Infinity), size - 1)
    res.writeHead(206, {
      'Access-Control-Expose-Headers': 'Content-Range',
      'Content-Range': `bytes ${from}-${end}/${size}`,
      'Content-Length': end - from + 1,
    })
    traffic.answers++
    pipeline(Readable.from(bytes(Number(from), end)), res, () => traffic.answers--)
  })
  return traffic
}

test('a long film is not downloaded as a whole', async ({ page }) => {
  const traffic = serveLong('/long.mp4', 128 * 1024 * 1024)
  await open(page, '/long.mp4')
  await expect(page.locator('#state')).toHaveText('paused')
  await expect.poll(() => traffic.answers).toBe(0)
  expect(host.requests[0].range).toBe(START)
  expect(traffic.sent).toBeLessThan(16 * 1024 * 1024)
})

// What XVP asks for first.
const START = 'bytes=0-8388607'
/** Promise a part of a film and break off after its first seven bytes. Chrome drops what the
 * page has not read when a connection breaks, so give the page the time to read them. */
const breakOff = (res, first, last, headers) => {
  res
    .writeHead(206, { 'Content-Length': last - first + 1, ...headers })
    .write(host.video.subarray(first, first + 7))
  setTimeout(() => res.destroy(), 250)
}
const breakStart = (res) =>
  breakOff(res, 0, 8388607, { 'Content-Range': `bytes 0-8388607/${host.size}` })

test('one large network chunk cannot evict the start before the first read', async ({ page }) => {
  await ask(
    page,
    async ({ player }, address) => {
      const bytes = await (await fetch('/night-signal.mp4')).arrayBuffer()
      const response = new Response(bytes, {
        status: 206,
        headers: {
          'Content-Range': `bytes 0-${bytes.byteLength - 1}/${bytes.byteLength}`,
          'Content-Length': String(bytes.byteLength),
        },
      })
      await player.open(address, { response })
    },
    host.url + '/exposed.mp4',
  )
  expect(host.requests.filter(({ range }) => range?.startsWith('bytes=0-'))).toEqual([])
})

test('a film starts with one request, also when the page has made it', async ({ page }) => {
  const ranges = () => host.requests.map(({ range }) => range)
  await open(page, '/exposed.mp4')
  await expect(page.locator('#state')).toHaveText('paused')
  // The answer brings the start, so nobody asks for that again.
  expect(ranges()[0]).toBe(START)
  expect(ranges().filter((range) => /^bytes=\d{1,6}-/.test(range))).toHaveLength(1)

  const again = (path, response) =>
    ask(
      page,
      async ({ player }, [url, kind]) => {
        const answers = {
          start: () => fetch(url, { headers: { Range: 'bytes=0-8388607' } }),
          'open end': () => fetch(url, { headers: { Range: 'bytes=0-' } }),
          'whole file': () => fetch(url),
          failure: () => Promise.reject(new Error('No connection')),
        }
        await player.open(url, { response: answers[kind]() })
        return player.playback.state
      },
      [host.url + path, response],
    )
  for (const [response, first] of [
    ['start', [START]],
    ['open end', ['bytes=0-']],
    ['whole file', [undefined]],
    ['failure', [START]],
  ]) {
    host.requests.length = 0
    expect(await again('/exposed.mp4', response)).toBe('paused')
    expect(ranges().filter((range) => !/^bytes=[1-9]/.test(range))).toEqual(first)
  }
})

test('a stream takes the manifest that the page has asked for, and only once', async ({ page }) => {
  streamRoutes(host.routes)
  host.routes.set('/moved.m3u8', (_, res) => res.writeHead(302, { Location: '/vod.m3u8' }).end())
  const run = (path, kind) =>
    ask(
      page,
      async ({ player }, [url, given]) => {
        const text = async () => new Response(await (await fetch(url)).text())
        const answers = {
          fetch: () => fetch(url),
          'without an address': text,
          'read before': () => fetch(url).then(async (answer) => (await answer.text(), answer)),
          failure: () => Promise.reject(new Error('No connection')),
          'not found': () => fetch(url + '.missing'),
        }
        await player.open(url, { response: answers[given]() })
        return [player.playback.state, player.playback.reader, player.playback.retries]
      },
      [host.url + path, kind],
    )
  host.routes.set('/vod.m3u8.missing', (_, res) => res.writeHead(404).end())
  for (const [path, kind, count] of [
    ['/vod.m3u8', 'fetch', 1],
    // The addresses inside belong to the place that the answer comes from.
    ['/moved.m3u8', 'fetch', 1],
    ['/vod.m3u8', 'without an address', 1],
    ['/vod.m3u8', 'read before', 2],
    ['/vod.m3u8', 'failure', 1],
    ['/vod.m3u8', 'not found', 1],
  ]) {
    host.requests.length = 0
    expect(await run(path, kind), kind).toEqual(['paused', 'HLS · Rust', 0])
    expect(host.requests.filter((request) => request.path === path)).toHaveLength(count)
  }
  // A live stream reads its playlist again, and nobody else can do that.
  const refused = await ask(
    page,
    ({ player }, url) =>
      player.open(url, { protocol: 'ts', response: fetch(url) }).catch((error) => error.message),
    host.url + '/vod.m3u8',
  )
  expect(refused).toBe('A response requires the address of a managed file, HLS or DASH.')
})

test('play() says whether it plays, and events tell about tracks, subtitles and seeks', async ({
  page,
}) => {
  streamRoutes(host.routes)
  host.routes.set('/titles.vtt', (_, res) => res.end('WEBVTT\n\n00:00.000 --> 00:09.000\nHello\n'))
  host.routes.set('/both.m3u8', (_, res) =>
    res.end(
      '#EXTM3U\n#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="s",NAME="English",LANGUAGE="en",URI="s.m3u8"\n' +
        '#EXT-X-STREAM-INF:BANDWIDTH=900000,RESOLUTION=640x360,SUBTITLES="s"\nvod.m3u8\n' +
        '#EXT-X-STREAM-INF:BANDWIDTH=901000,RESOLUTION=640x360,SUBTITLES="s"\nvod.m3u8?b\n',
    ),
  )
  host.routes.set('/s.m3u8', (_, res) =>
    res.end('#EXTM3U\n#EXT-X-TARGETDURATION:9\n#EXTINF:9,\ntitles.vtt\n#EXT-X-ENDLIST\n'),
  )
  const result = await ask(
    page,
    async ({ player }, url) => {
      const log = []
      const stop = new AbortController()
      const types = ['trackschange', 'subtitleschange', 'seeking', 'seeked']
      for (const type of types)
        player.on(type, (event) => log.push([type, event]), { signal: stop.signal })
      const of = (type) => log.filter(([name]) => name === type).map(([, event]) => event)
      const until = async (check) => {
        while (!check()) await new Promise((done) => setTimeout(done, 10))
      }
      player.muted = true
      await player.open(url + '/both.m3u8')
      const offered = [of('trackschange').at(-1).tracks.length]
      const texts = () => of('subtitleschange').at(-1)
      await until(() => texts()?.tracks.length)
      offered.push(texts().tracks[0].label, texts().selected)
      player.subtitles.select(0)
      await until(() => texts().selected === 0)
      const kinds = () =>
        of('trackschange')
          .at(-1)
          .tracks.filter(({ kind }) => kind === 'video')
      await player.tracks.select('video', 1)
      await until(() => kinds()[1].pinned)
      const changes = of('trackschange').length
      await player.play()
      const { state } = player.playback
      player.seek(4)
      await until(() => of('seeked').length)
      const paused = player.play().catch((error) => error.name)
      stop.abort()
      player.pause()
      await player.play().then(() => player.pause())
      return {
        offered,
        state,
        paused: await paused,
        few: changes < 8,
        seeks: [of('seeking'), of('seeked')].map((all) =>
          all.map((at) => Math.round(at.currentTime)),
        ),
      }
    },
    host.url,
  )
  expect(result).toEqual({
    offered: [2, 'English', null],
    state: 'playing',
    paused: 'AbortError',
    few: true,
    seeks: [[4], [4]],
  })
  // Nothing to play is a mistake of the page.
  const nothing = await ask(page, async ({ player }) => {
    player.close?.()
    await player.open('/nothing.mp4').catch(() => {})
    return player.play().catch((error) => error.message)
  })
  expect(nothing).toBe('Open a source before starting playback.')
})

for (const path of ['/first.mp4', '/vod.m3u8'])
  test(`a seek that fails does not arrive: ${path}`, async ({ page }) => {
    streamRoutes(host.routes)
    await ask(
      page,
      async ({ player }, url) => {
        window.log = []
        for (const type of ['seeking', 'seeked', 'error'])
          player.on(type, () => window.log.push(type))
        player.muted = true
        await player.open(url)
      },
      host.url + path,
    )
    // The film from 48 seconds on, which nobody has read ahead yet.
    const late = [...host.routes.keys()].filter((name) => /^\/vod2[4-9]\.ts$/.test(name))
    for (const name of ['/first.mp4', ...late])
      host.routes.set(name, (_, res) => res.writeHead(403).end())
    await ask(page, ({ player }) => player.seek(50))
    await expect.poll(() => page.evaluate(() => window.log)).toContain('error')
    expect(await page.evaluate(() => window.log)).toEqual(['seeking', 'error'])
  })

for (const [kind, first, second] of [
  ['file', '/first.mp4', '/second.mp4'],
  ['stream', '/vod.m3u8', '/next/vod.m3u8'],
])
  test(`the next ${kind} of a queue is ready before its turn`, async ({ page }) => {
    streamRoutes(host.routes)
    for (const [path, answer] of Array.from(host.routes))
      if (path.startsWith('/vod')) host.routes.set('/next' + path, answer)
    const about = () => host.requests.filter(({ path }) => path.startsWith(second.slice(0, 5)))
    const opened = await ask(
      page,
      async ({ player }, sources) => {
        player.muted = true
        await player.queue.replace(sources.map((source) => ({ source })))
        // Nobody needs the next title yet.
        await player.play()
        await new Promise((done) => setTimeout(done, 1000))
        return player.queue.index
      },
      [host.url + first, host.url + second],
    )
    expect(opened).toBe(0)
    expect(about()).toHaveLength(0)
    await ask(page, ({ player }) => player.seek(player.playback.duration - 6))
    await expect.poll(() => about().length).toBeGreaterThan(0)
    // It has time to get ready, and asks for no more than that.
    await expect.poll(() => ask(page, ({ player }) => player.currentTime)).toBeGreaterThan(57)
    const before = about().length
    expect(before).toBeLessThan(5)
    // From now on the server answers nothing about it.
    const answers = new Map(host.routes)
    let held = []
    for (const path of new Set(['/second.mp4', ...answers.keys()]))
      if (path.startsWith(second.slice(0, 5)))
        host.routes.set(path, (...request) => {
          const answer = answers.get(path) ?? ((_, __, send) => send())
          if (held) held.push(() => answer(...request))
          else answer(...request)
        })
    await expect
      .poll(
        () =>
          ask(page, ({ player }) => [
            player.queue.index,
            player.playback.state,
            player.playback.currentTime > 0.3,
          ]),
        { timeout: 10_000 },
      )
      .toEqual([1, 'playing', true])
    held.forEach((answer) => answer())
    held = undefined
    await expect
      .poll(() => ask(page, ({ player }) => player.currentTime), { timeout: 10_000 })
      .toBeGreaterThan(4)
  })

test('the next title does not wait for what lies behind the media of a film', async ({ page }) => {
  // An index at the end of a film can be larger than what the player keeps.
  serveLong('/long.mp4', 40 * 1024 * 1024)
  await ask(
    page,
    async ({ player }, url) => {
      player.muted = true
      await player.queue.replace([{ source: url + '/long.mp4' }, { source: url + '/second.mp4' }])
      player.seek(player.playback.duration - 14)
      await player.play()
    },
    host.url,
  )
  await expect
    .poll(() => host.requests.some(({ path }) => path === '/second.mp4'), { timeout: 15_000 })
    .toBe(true)
  const left = await ask(page, ({ player }) => player.playback.duration - player.currentTime)
  expect(left).toBeGreaterThan(5)
})

test('the ads of a title in a queue get no more access than the title', async ({ page }) => {
  streamRoutes(host.routes)
  const foreign = host.url.replace('127.0.0.1', 'localhost')
  const breaks = [
    `X-ASSET-LIST="${host.url}/ads.json"`,
    `X-ASSET-URI="${foreign}/foreign.mp4"`,
  ].map(
    (ad, i) =>
      `#EXT-X-DATERANGE:ID="${i}",CLASS="com.apple.hls.interstitial",` +
      `START-DATE="2026-01-01T00:00:0${i + 1}Z",X-RESUME-OFFSET=0,${ad}`,
  )
  const stream = await (await fetch(host.url + '/vod.m3u8')).text()
  const list = stream.replace(
    '#EXTINF',
    ['#EXT-X-PROGRAM-DATE-TIME:2026-01-01T00:00:00Z', ...breaks, '#EXTINF'].join('\n'),
  )
  const type = { 'Content-Type': 'application/json' }
  host.routes.set('/ads.m3u8', (_, res) => res.end(list))
  host.routes.set('/ads.json', ({ headers }, res) => {
    const known = headers['x-xvp-test'] === 'local'
    const ads = { ASSETS: [{ URI: '/ad.mp4', DURATION: 10 }] }
    res.writeHead(known ? 200 : 401, type).end(JSON.stringify(ads))
  })
  await ask(
    page,
    async ({ player }, source) => {
      window.seen = []
      window.breaks = player.playInterstitials((current) => {
        if (current?.playing && !window.seen.includes(current.id)) window.seen.push(current.id)
        if (current?.playing) window.breaks.skip()
      })
      player.muted = true
      const requests = { headers: { 'X-XVP-Test': 'local' }, allowedOrigins: [] }
      await player.queue.replace([{ source, options: { requests } }])
      await player.play()
    },
    host.url + '/ads.m3u8',
  )
  await expect.poll(() => ask(page, ({ player }) => player.currentTime)).toBeGreaterThan(3)
  expect(await page.evaluate(() => window.seen)).toEqual(['0'])
  const asked = (name) =>
    host.requests.filter(({ path, method }) => path === name && method === 'GET')
  expect(asked('/ads.json').map(({ tagged }) => tagged)).toEqual([true])
  expect(asked('/ad.mp4').every(({ tagged }) => tagged)).toBe(true)
  expect(asked('/foreign.mp4')).toEqual([])
})

test('a page with the content security policy of the guide plays everything', async ({ page }) => {
  streamRoutes(host.routes)
  const guide = readFileSync('packages/xvp-web/docs/hosting.md', 'utf8')
  const [, policy] = /^Content-Security-Policy: (.*)$/m.exec(guide)
  // The page of this test has styles and fonts of its own.
  const own = "; style-src 'self' 'unsafe-inline'; font-src 'self'"
  const media = host.url.replace('127.0.0.1', 'localhost')
  const header = policy.replace('https://media.example.org', media) + own
  const types = { '.html': 'text/html', '.css': 'text/css', '.wasm': 'application/wasm' }
  for (const file of readdirSync('dist', { recursive: true })) {
    const type = types[extname(file)] ?? (/\.m?js$/.test(file) && 'text/javascript')
    if (!type) continue
    const headers = { 'Content-Type': type, 'Content-Security-Policy': header }
    const answer = (_, res) => res.writeHead(200, headers).end(readFileSync(join('dist', file)))
    host.routes.set('/' + file.replace('index.html', ''), answer)
  }
  await page.addInitScript(() => {
    window.refused = []
    document.addEventListener('securitypolicyviolation', ({ violatedDirective, blockedURI }) =>
      window.refused.push(violatedDirective + ' ' + blockedURI),
    )
  })
  await page.goto(host.url)
  await expect(page.locator('#state')).toHaveText('paused')
  for (const [path, software] of [
    ['/first.mp4', false],
    ['/first.mp4', true],
    ['/vod.m3u8', false],
  ])
    expect(
      await ask(
        page,
        async ({ player }, [url, wanted]) => {
          player.muted = true
          await player.open(url, { software: wanted })
          await player.play()
          return player.state
        },
        [media + path, software],
      ),
    ).toBe('playing')
  expect(await page.evaluate(() => window.refused)).toEqual([])
  // It is in force: no other server gets a request.
  await page.evaluate(() => fetch('https://other.test/').catch(() => {}))
  expect(await page.evaluate(() => window.refused)).toEqual(['connect-src https://other.test/'])
})

test('the next title waits where data costs money, and does not stay ready for long', async ({
  page,
}) => {
  const about = () => host.requests.filter(({ path, range }) => path === '/second.mp4' && range)
  await ask(
    page,
    async ({ player }, url) => {
      const { setTimeout } = window
      // The minute that a title stays ready is over at once.
      window.setTimeout = (run, ms, ...rest) => setTimeout(run, ms === 60_000 ? 300 : ms, ...rest)
      window.connection = { saveData: true }
      Object.defineProperty(navigator, 'connection', { get: () => window.connection })
      player.muted = true
      await player.queue.replace([{ source: url + '/first.mp4' }, { source: url + '/second.mp4' }])
      player.seek(player.playback.duration - 15)
      await player.play()
      await new Promise((done) => setTimeout(done, 1500))
    },
    host.url,
  )
  expect(about()).toHaveLength(0)
  await page.evaluate(() => (window.connection = { saveData: false }))
  await expect.poll(() => about().length).toBe(1)
  await expect.poll(() => about().length).toBeGreaterThan(1)
  await ask(page, ({ player }) => player.pause())
  // Nothing gets ready while the viewer is away.
  await page.waitForTimeout(1000)
  const { length } = about()
  await page.waitForTimeout(1000)
  expect(about()).toHaveLength(length)
})

test('a start that breaks off, a gateway failure and a truncated range all recover', async ({
  page,
}) => {
  let reads = 0
  host.routes.set('/stable.mp4', (req, res, send) => {
    res.setHeader('Access-Control-Expose-Headers', 'Content-Range, ETag')
    res.setHeader('ETag', '"version-1"')
    if (++reads === 1) return breakStart(res)
    if (reads === 2) return res.writeHead(503).end()
    if (reads === 3) return breakOff(res, ...req.headers.range.match(/\d+/g).map(Number))
    send()
  })
  await open(page, '/stable.mp4')
  await expect(page.locator('#state')).toHaveText('paused')
  // Nothing that arrived is requested again.
  const first = host.requests.slice(0, 4).map(({ range }) => Number(/\d+/.exec(range)[0]))
  expect(first).toEqual([0, 7, 7, 14])
  await page.keyboard.press('ArrowRight')
  await expect(page.locator('#current')).toHaveText('0:05')
  await expect(page.locator('#state')).toHaveText('paused')
})

test('an equal-sized replacement cannot supply bytes after a seek', async ({ page }) => {
  let tag = '"version-1"'
  host.routes.set('/replaced.mp4', (_, res, send) => {
    res.setHeader('Access-Control-Expose-Headers', 'Content-Range, ETag')
    res.setHeader('ETag', tag)
    send()
  })
  await open(page, '/replaced.mp4')
  await expect(page.locator('#state')).toHaveText('paused')
  tag = '"version-2"'
  // Behind the first request of 8 MiB, so the player has to ask again.
  await seek(page, 25)
  await expect(page.locator('#audio-warning')).toContainText('Media changed')
})

test('range readers bound retries and respect permanent errors and server backoff', async ({
  page,
}) => {
  test.setTimeout(60000)
  for (const [status, tag, backoff, attempts] of [
    [503, '"v1"', false, 6],
    [503, 'W/"v1"', false, 6],
    [503, '"v1"', true, 1],
    [403, '"v1"', false, 1],
  ]) {
    let reads = 0
    host.routes.set('/retry.mp4', (req, res) => {
      res.setHeader('Access-Control-Expose-Headers', 'Content-Range, ETag, Retry-After')
      res.setHeader('ETag', tag)
      if (req.headers.range === START) return breakStart(res)
      if (backoff) res.setHeader('Retry-After', '120')
      reads++
      res.writeHead(status).end()
    })
    await open(page, '/retry.mp4')
    await expect.poll(() => reads, { timeout: 12000 }).toBe(attempts)
    await expect(page.locator('#state')).toHaveText('error')
    expect(reads).toBe(attempts)
  }
})

const playhead = (page) => ask(page, (player) => player.currentTime)

test('a file plays through an outage longer than its request retries', async ({ page }) => {
  test.setTimeout(90000)
  let down = false
  let refused = 0
  host.routes.set('/outage.mp4', (req, res, send) => {
    if (!down) return send()
    // Alternate a gateway error with a reset connection.
    if (++refused % 2) res.writeHead(503).end()
    else res.destroy()
  })
  await open(page, '/outage.mp4')
  await expect(page.locator('#state')).toHaveText('paused')
  const decoder = await page.locator('#decoder').textContent()
  await toggle(page)
  await expect.poll(() => playhead(page)).toBeGreaterThan(1)
  down = true
  // Each reader spends its six attempts. The player then opens new readers at
  // the playhead, and those fail too until the source returns.
  await expect.poll(() => refused, { timeout: 30000 }).toBeGreaterThan(12)
  const stopped = await playhead(page)
  down = false
  await expect(page.locator('#state')).toHaveText('playing', { timeout: 30000 })
  await expect.poll(() => playhead(page), { timeout: 15000 }).toBeGreaterThan(stopped + 2)
  await expect(page.locator('#decoder')).toHaveText(decoder)
})

test('a denied file read ends playback without reopening readers', async ({ page }) => {
  let denied = false
  let refused = 0
  host.routes.set('/denied.mp4', (req, res, send) => {
    if (!denied) return send()
    refused++
    res.writeHead(403).end()
  })
  await open(page, '/denied.mp4')
  await expect(page.locator('#state')).toHaveText('paused')
  await toggle(page)
  await expect.poll(() => playhead(page)).toBeGreaterThan(1)
  denied = true
  await expect(page.locator('#state')).toHaveText('error', { timeout: 20000 })
  // One refusal per reader. No retries and no replacement readers.
  expect(refused).toBeLessThanOrEqual(2)
})

test('on-demand HLS reconnects after an outage and resumes at the playhead', async ({ page }) => {
  test.setTimeout(90000)
  streamRoutes(host.routes)
  let down = false
  let refused = 0
  // Replacing the handler of an existing path adds no entry to the map.
  for (const [path, route] of host.routes) {
    if (!/^\/vod\d+\.ts$/.test(path)) continue
    host.routes.set(path, (req, res, send) => {
      if (!down) return route(req, res, send)
      refused++
      res.writeHead(503).end()
    })
  }
  await open(page, '/master.m3u8')
  await expect(page.locator('#state')).toHaveText('paused')
  await toggle(page)
  const position = () => page.locator('video').evaluate((video) => video.currentTime)
  await expect.poll(position).toBeGreaterThan(2)
  // Seek past the buffered media so the next segment request meets the outage.
  down = true
  await seek(page, 40)
  await expect(page.locator('#state')).toHaveText('reconnecting', { timeout: 20000 })
  expect(refused).toBeGreaterThan(0)
  await expect(page.locator('#duration')).toHaveText('1:00')
  down = false
  await expect(page.locator('#state')).toHaveText('playing', { timeout: 30000 })
  await expect.poll(position, { timeout: 15000 }).toBeGreaterThan(41)
  expect(Number(await page.locator('#retries').textContent())).toBeGreaterThan(0)
})

test('inconsistent initial byte ranges are rejected before creating readers', async ({ page }) => {
  host.routes.set('/wrong.mp4', (_, res) =>
    res
      .writeHead(206, {
        'Access-Control-Expose-Headers': 'Content-Range',
        'Content-Range': 'bytes 9-10/50',
      })
      .end('xx'),
  )
  await open(page, '/wrong.mp4')
  await expect(page.locator('#audio-warning')).toContainText('Invalid media range')
  expect(host.requests).toHaveLength(1)
})

test('allows bounded downloads when the server ignores ranges', async ({ page }) => {
  await open(page, '/whole')
  await expect(page.locator('#format')).toContainText('H.264')
  await toggle(page)
  await expect(page.locator('#current')).toHaveText('0:01')
  expect(host.requests).toHaveLength(1)
})
test('rejects invalid URLs and reports network, size and CORS errors', async ({ page }) => {
  await page.locator('#url-open').click()
  await page.locator('#url').fill('file:///movie.mp4')
  await page.locator('#url').press('Enter')
  await expect(page.locator('#url')).toHaveAttribute('aria-invalid', 'true')
  await page.keyboard.press('Escape')
  for (const [path, message] of [
    ['/large', '64 MiB'],
    ['/missing', '404'],
    ['/blocked', 'CORS'],
  ]) {
    await open(page, path)
    // The page names the cause. On the picture, a viewer reads what happened in plain words.
    await expect(page.locator('#audio-warning')).toContainText(message)
    await expect(page.locator('#status')).toHaveText(/^[A-Z][^()\d]+\.$/)
  }
})
test('a new source cancels a pending URL', async ({ page }) => {
  // Every part that is there shows as a white piece between two clear ones.
  const buffered = () => loaded(page)
  await expect.poll(buffered).toContain('linear-gradient')
  // The Rust file queue only holds a short interval. Seeking should retire
  // those samples, even if the underlying file itself is already local.
  await page.keyboard.press('ArrowRight')
  await expect
    .poll(async () => parseFloat(/[\d.]+%/.exec(await buffered())?.[0]))
    .toBeGreaterThan(7)
  await open(page, '/hang')
  await expect.poll(() => host.requests.length).toBeGreaterThan(0)
  await expect.poll(buffered).toBe('none')
  await page.locator('#sample').click()
  await expect(page.locator('#name')).toHaveText('Night Signal')
  await expect(page.locator('#state')).toHaveText('paused')
})

test('HLS master playlist plays, seeks, changes speed and hands back to WASM', async ({ page }) => {
  streamRoutes(host.routes)
  await open(page, '/master.m3u8?token=test')
  await expect(page.locator('#demuxer')).toHaveText('HLS · Rust')
  await expect(page.locator('#state')).toHaveText('paused')
  await expect(page.locator('#duration')).toHaveText('1:00')
  // Compare the painted endpoint with real MSE media, not seekability.
  await expect
    .poll(() =>
      page.evaluate(() => {
        const ranges = part('video').buffered
        const stops = getComputedStyle(part('#loaded')).backgroundImage.match(/[\d.]+%/g)
        if (!ranges.length || !stops) return false
        const end = (ranges.end(ranges.length - 1) / Number(part('#seek').max)) * 100
        return end > 0 && Math.abs(parseFloat(stops.at(-1)) - end) < 0.01
      }),
    )
    .toBe(true)
  await toggle(page)
  await expect(page.locator('#current')).toHaveText('0:01')
  await ask(page, ({ player }) => (player.playbackRate = 1.5))
  await page.keyboard.press('ArrowRight')
  await expect.poll(() => page.locator('video').evaluate((v) => v.currentTime)).toBeGreaterThan(5)
  await page.locator('#sample').click()
  await expect(page.locator('video')).toHaveCount(0)
  await expect(page.locator('#transport')).toHaveText('Rust · WASM')
  await expect(page.locator('#state')).toHaveText('paused')
})

test('HLS keeps the time of a declared gap and jumps over it', async ({ page }) => {
  streamRoutes(host.routes)
  const part = (n) => '#EXTINF:2,\nvod' + n + '.ts\n'
  const gap = '#EXTINF:2,\n#EXT-X-GAP\nunavailable.ts\n'
  host.routes.set('/gap.m3u8', (_, res) =>
    res
      .writeHead(200, { 'Content-Type': 'application/vnd.apple.mpegurl' })
      .end(
        '#EXTM3U\n#EXT-X-TARGETDURATION:2\n' +
          [0, 1, 2].map(part).join('') +
          gap +
          [4, 5, 6].map(part).join('') +
          '#EXT-X-ENDLIST\n',
      ),
  )
  await open(page, '/gap.m3u8')
  await expect(page.locator('#state')).toHaveText('paused')
  await expect(page.locator('#duration')).toHaveText('0:14')
  const video = page.locator('video')
  await expect
    .poll(() =>
      video.evaluate(({ buffered }) =>
        Array.from(buffered, (_, i) => Math.round(buffered.start(i))),
      ),
    )
    .toEqual([0, 8])
  await video.evaluate((v) => {
    window.seen = []
    v.currentTime = 5
    const note = () => {
      window.seen.push(v.currentTime)
      requestAnimationFrame(note)
    }
    v.addEventListener('playing', note, { once: true })
  })
  await toggle(page)
  await expect.poll(() => video.evaluate((v) => v.currentTime)).toBeGreaterThan(8.5)
  // The clock never runs where there is no picture.
  expect((await page.evaluate(() => window.seen)).filter((t) => t > 6.1 && t < 7.9)).toEqual([])
  // A seek into the gap goes to its end.
  await video.evaluate((v) => {
    v.pause()
    v.currentTime = 7
  })
  await expect.poll(() => video.evaluate((v) => v.currentTime)).toBeGreaterThan(7.9)
  await expect(page.locator('#retries')).toHaveText('0')
  expect(host.requests.some((r) => r.path === '/unavailable.ts')).toBe(false)
})

test('live HLS plays what it has when its window expires, then joins again', async ({ page }) => {
  streamRoutes(host.routes)
  let reads = 0
  host.routes.set('/jump.m3u8', (_, res) => {
    const first = reads++ > 0 ? 10 : 0
    const parts = [0, 1, 2].map((n) => '#EXTINF:2,\nvod' + (first + n) + '.ts\n').join('')
    res
      .writeHead(200, { 'Content-Type': 'application/vnd.apple.mpegurl' })
      .end('#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:' + first + '\n' + parts)
  })
  await open(page, '/jump.m3u8')
  await expect(page.locator('#state')).toHaveText('paused')
  const video = page.locator('video')
  await video.evaluate((v) => {
    v.currentTime = 4.5
  })
  await toggle(page)
  await expect.poll(() => video.evaluate((v) => v.currentTime)).toBeGreaterThan(20.5)
  await expect(page.locator('#state')).not.toHaveText('error')
  await expect(page.locator('#retries')).toHaveText('0')
})

test('HLS presents video across discontinuities with matching frame timestamps', async ({
  page,
}) => {
  const segments = streamRoutes(host.routes)
  // The final segment has complete audio through the last video frame. Repeating it
  // realigns the next keyframe exactly without waiting a minute for the live loop.
  const part = '#EXTINF:2,\nvod' + (segments.length - 1) + '.ts\n'
  const playlist = [part, part, part].join('#EXT-X-DISCONTINUITY\n')
  host.routes.set('/loop.m3u8', (_, res) =>
    res
      .writeHead(200, { 'Content-Type': 'application/vnd.apple.mpegurl' })
      .end('#EXTM3U\n#EXT-X-TARGETDURATION:2\n' + playlist + '#EXT-X-ENDLIST\n'),
  )
  await open(page, '/loop.m3u8')
  await expect(page.locator('#state')).toHaveText('paused')
  const video = page.locator('video')
  await toggle(page)
  // The audio clock advances even if MSE discards the entire second group of pictures.
  await expect.poll(() => video.evaluate((v) => v.currentTime)).toBeGreaterThan(3.5)
  expect(await video.evaluate((v) => v.getVideoPlaybackQuality().totalVideoFrames)).toBeGreaterThan(
    70,
  )
})

for (const path of ['/live.m3u8', '/rewind.m3u8', '/channel.ts']) {
  test('plays and pauses live ' + path, async ({ page }) => {
    streamRoutes(host.routes)
    await open(page, path)
    await expect(page.locator('#state')).toHaveText('paused', { timeout: 10000 })
    if (path === '/channel.ts') {
      await expect(page.locator('#transport')).toHaveText('Rust · WASM')
      await expect(page.locator('#decoder')).toHaveText('WebCodecs + WASM audio')
      await expect(page.locator('video')).toHaveCount(0)
    }
    await expect(page.locator('#go-live')).toHaveText('LIVE')
    await expect(page.locator('#time')).toBeHidden()
    const live = page.locator('#go-live')
    const slider = page.locator('#seek')
    if (path === '/rewind.m3u8') {
      await expect(slider).toBeVisible()
      await expect(slider).toHaveAttribute('aria-valuetext', 'LIVE')
      await expect
        .poll(() => slider.evaluate(({ max, min }) => Number(max) - Number(min)))
        .toBeGreaterThan(20)
      const position = () => page.locator('video').evaluate((video) => video.currentTime)
      const present = await position()
      await slider.press('Home')
      await expect.poll(position).toBeLessThan(present - 20)
      await expect(page.locator('#current')).toHaveText(/^−0:[234]\d$/)
      await expect(slider).toHaveAttribute('aria-valuetext', /^−0:[234]\d from live$/)
      await expect(page.locator('#state')).toHaveText('paused')
      await live.click()
      await expect.poll(position).toBeGreaterThan(present - 1)
      await expect(page.locator('#state')).toHaveText('playing')
      await expect(live).toBeDisabled()
      // An arrow goes back a little, and further on there is only live.
      await page.keyboard.press('ArrowLeft')
      await expect(live).toBeEnabled()
      await expect(page.locator('#current')).toHaveText(/^−0:0[5-9]$/)
      await page.keyboard.press('l')
      await expect(live).toBeDisabled()
      await toggle(page)
      await expect(page.locator('#state')).toHaveText('paused')
    } else {
      // There is no other place to go to, so this only says that it is live.
      await expect(slider).toBeHidden()
      await expect(live).toBeDisabled()
    }
    await toggle(page)
    await expect
      .poll(async () => Number(await page.locator('#frames').innerText()))
      .toBeGreaterThan(15)
    await toggle(page)
    await expect(page.locator('#state')).toHaveText('paused')
  })
}

test('live HLS retries a gateway failure but stops immediately on access denial', async ({
  page,
}) => {
  streamRoutes(host.routes)
  const manifest = host.routes.get('/live.m3u8')
  let failures = 0
  await open(page, '/live.m3u8')
  await expect(page.locator('#state')).toHaveText('paused', { timeout: 10000 })
  await toggle(page)
  await expect(page.locator('#state')).toHaveText('playing')
  const original = await page.locator('video').elementHandle()
  host.routes.set('/live.m3u8', (req, res) => {
    if (++failures === 1) return res.writeHead(502).end()
    return manifest(req, res)
  })
  await expect.poll(() => failures).toBeGreaterThanOrEqual(2)
  expect(await original.evaluate((video) => video.isConnected)).toBe(true)
  expect(await page.locator('#retries').textContent()).toBe('0')
  let denied = 0
  host.routes.set('/live.m3u8', (_, res) => {
    denied++
    res.writeHead(403).end()
  })
  await expect(page.locator('#state')).toHaveText('error')
  await expect(page.locator('#audio-warning')).toContainText('403')
  expect(denied).toBe(1)
})

test('a live play request that never starts recovers on a fresh element', async ({
  page,
  browserName,
}) => {
  streamRoutes(host.routes)
  await open(page, '/live.m3u8')
  await expect(page.locator('#state')).toHaveText('paused', { timeout: 10000 })
  const original = await page.locator('video').elementHandle()
  await original.evaluate((video) => {
    video.play = () => {
      delete video.play
      return new Promise(() => {})
    }
  })
  await toggle(page)
  await expect(page.locator('#state')).toHaveText('buffering')
  await expect(page.locator('#retries')).toHaveText('1', { timeout: 9000 })
  await expect(page.locator('#state')).toHaveText('playing', { timeout: 8000 })
  // Safari allows sound only in an element that a press has started, so that one goes on.
  expect(await original.evaluate((video) => video.isConnected)).toBe(browserName === 'webkit')
  await expect
    .poll(() => page.locator('video').evaluate((video) => video.currentTime))
    .toBeGreaterThan(0.5)
})

test('MP3 radio shows the current title as text and clears it on cue', async ({ page }) => {
  radioSuite(host)
  await open(page, '/radio-mp3', 'icy')
  await expect(page.locator('#state')).toHaveText('paused')
  await expect(page.locator('#pip')).toBeHidden()
  const label = page.locator('#audio-stage strong')
  await expect(label).toBeVisible()
  const initial = await label.textContent()
  await label.evaluate((node) => {
    window.titles = []
    new MutationObserver(() => window.titles.push(node.textContent)).observe(node, {
      childList: true,
    })
  })
  await toggle(page)
  await expect
    .poll(() => page.evaluate(() => window.titles))
    .toEqual(['صوت', 'Signal <b>two</b>', initial])
  await expect(label.locator('b')).toHaveCount(0)
  await toggle(page)
  await expect(page.locator('#state')).toHaveText('paused')
  await open(page, '/movie.mp4')
  await expect(page.locator('#audio-stage')).toBeHidden()
})

test('live WASM reads one response, pauses, resumes and aborts a blocked read', async ({
  page,
}) => {
  const [first] = streamRoutes(host.routes)
  let closed = false
  host.routes.set('/broadcast.ts', (_, res) => {
    res.once('close', () => {
      closed = true
    })
    res.writeHead(200, { 'Content-Type': 'video/mp2t' })
    res.write(first)
  })
  await open(page, '/broadcast.ts', 'ts-wasm')
  await expect(page.locator('#state')).toHaveText('paused')
  await expect(page.locator('#decoder')).toHaveText('FFmpeg · WASM')
  await expect(page.locator('video')).toHaveCount(0)
  await expect(page.locator('#seek')).toBeHidden()
  const frames = async () => Number(await page.locator('#frames').textContent())
  await toggle(page)
  await expect.poll(frames).toBeGreaterThan(5)
  await toggle(page)
  await expect(page.locator('#state')).toHaveText('paused')
  const paused = await frames()
  await toggle(page)
  await expect.poll(frames).toBeGreaterThan(paused)
  await expect(page.locator('#state')).toHaveText('buffering')
  // The picture on screen can be saved while more is on its way.
  const saved = page.waitForEvent('download')
  await page.locator('#settings').click()
  await page.getByRole('menuitem', { name: 'More' }).click()
  await page.getByRole('menuitem', { name: 'Save this picture' }).click()
  expect((await saved).suggestedFilename()).toMatch(/\.png$/)
  expect(host.requests.map((r) => r.method)).toEqual(['GET'])
  expect(closed).toBe(false)
  await page.locator('#sample').click()
  await expect.poll(() => closed).toBe(true)
  await expect(page.locator('#state')).toHaveText('paused')
  await expect(page.locator('#seek')).toBeVisible()
})

for (const mode of ['unavailable', 'late failure']) {
  test('live MPEG-TS uses software when WebCodecs reports ' + mode, async ({ page }) => {
    streamRoutes(host.routes)
    await page.evaluate((failure) => {
      if (failure === 'unavailable') {
        Object.defineProperty(window, 'VideoDecoder', { value: undefined })
      } else {
        VideoDecoder.prototype.decode = () => {
          throw new DOMException('Decoder lost', 'EncodingError')
        }
      }
    }, mode)
    await open(page, '/channel.ts')
    await expect(page.locator('#decoder')).toHaveText('FFmpeg · WASM', { timeout: 10000 })
    await expect(page.locator('#state')).toHaveText('paused', { timeout: 10000 })
    await toggle(page)
    await expect
      .poll(async () => Number(await page.locator('#frames').textContent()))
      .toBeGreaterThan(10)
    expect(host.requests.length).toBe(mode === 'unavailable' ? 1 : 2)
  })
}

test('a live channel rejoins twice and a new source cancels the next retry', async ({ page }) => {
  test.setTimeout(50000)
  streamRoutes(host.routes)
  let opens = 0
  host.routes.set('/short.ts', (req, res) => {
    const segment = host.routes.get('/vod' + opens++ + '.ts')
    segment(req, res)
  })
  await open(page, '/short.ts')
  await expect(page.locator('#state')).toHaveText('paused')
  await toggle(page)
  for (let i = 1; i <= 2; i++) {
    await expect(page.locator('#state')).toHaveText('reconnecting', { timeout: 10000 })
    await expect(page.locator('#retries')).toHaveText(String(i), { timeout: 8000 })
    await expect(page.locator('#state')).toHaveText('playing')
    await expect
      .poll(async () => Number(await page.locator('#frames').textContent()))
      .toBeGreaterThan(6)
  }
  await expect(page.locator('#state')).toHaveText('reconnecting', { timeout: 10000 })
  await toggle(page)
  await expect(page.locator('#state')).toHaveText('paused')
  await page.locator('#sample').click()
  await expect(page.locator('#transport')).toHaveText('Rust · WASM')
  await expect(page.locator('#state')).toHaveText('paused')
  await toggle(page)
  await expect(page.locator('#current')).toHaveText('0:05', { timeout: 8000 })
  expect(opens).toBe(3)
  await expect(page.locator('video')).toHaveCount(0)
})

test('a stalled live response is closed before reconnecting', async ({ page }) => {
  const [first] = streamRoutes(host.routes)
  let opens = 0
  let closed = false
  let overlapped = false
  host.routes.set('/stall.ts', (req, res) => {
    if (opens++ === 0) {
      res.once('close', () => {
        closed = true
      })
      // Keep the response open after a complete two-second segment.
      res.writeHead(200, { 'Content-Type': 'video/mp2t' })
      res.write(first)
    } else {
      overlapped ||= !closed
      host.routes.get('/channel.ts')(req, res)
    }
  })
  await open(page, '/stall.ts')
  await expect(page.locator('#state')).toHaveText('paused')
  await toggle(page)
  await expect(page.locator('#state')).toHaveText('playing')
  await expect(page.locator('#state')).toHaveText('reconnecting', { timeout: 13000 })
  await expect.poll(() => closed).toBe(true)
  await expect(page.locator('#state')).toHaveText('playing', { timeout: 10000 })
  await expect(page.locator('#retries')).toHaveText('1')
  expect(opens).toBe(2)
  expect(overlapped).toBe(false)
})

test('M3U resolves a redirected playlist, filters unsafe entries and switches sources', async ({
  page,
}) => {
  host.routes.set('/channels.m3u', (_, res) =>
    res.writeHead(302, { Location: '/tv/list.m3u' }).end(),
  )
  host.routes.set('/tv/list.m3u', (_, res) =>
    res.end(
      [
        '\uFEFF#EXTM3U',
        '#EXTINF:-1,Ignored',
        'file:///invalid.mp4',
        'javascript:alert(1)',
        'http://user:pass@example.com/invalid',
        'nested.m3u',
        '#EXTINF:-1,First, English',
        '../movie.mp4?token=private',
        '#EXTINF:-1,<b>Second</b>',
        'next.mp4',
      ].join('\r\n'),
    ),
  )
  await open(page, '/channels.m3u')
  const picker = page.getByRole('combobox', { name: 'Playlist', exact: true })
  await expect(picker.locator('option')).toHaveText(['First, English', '<b>Second</b>'])
  await expect(page.locator('#state')).toHaveText('paused')
  expect(host.requests.some((r) => r.path === '/movie.mp4')).toBe(true)
  expect(host.requests.some((r) => r.path === '/tv/next.mp4')).toBe(false)
  expect(await picker.innerHTML()).not.toContain('private')
  await picker.selectOption('1')
  await expect.poll(() => host.requests.some((r) => r.path === '/tv/next.mp4')).toBe(true)
  await expect(page.locator('#state')).toHaveText('paused')
  await page.locator('#sample').click()
  await expect(picker).toHaveCount(0)
  await expect(page.locator('#entry option')).toHaveCount(0)
})

test('PLS orders stations by number and filters unsafe or nested sources', async ({ page }) => {
  host.routes.set('/tv/stations.PLS', (_, res) =>
    res.end(
      [
        '[playlist]',
        'Title4=Second',
        'File4=next.mp4',
        'File2=../movie.mp4?token=private',
        'Title2=First',
        'File1=file:///invalid.mp4',
        'File3=nested.pls',
        'Version=2',
      ].join('\r\n'),
    ),
  )
  await open(page, '/tv/stations.PLS')
  const picker = page.getByRole('combobox', { name: 'Playlist', exact: true })
  await expect(picker.locator('option')).toHaveText(['First', 'Second'])
  await expect(page.locator('#state')).toHaveText('paused')
  expect(host.requests.some((r) => r.path === '/movie.mp4')).toBe(true)
  expect(await picker.innerHTML()).not.toContain('private')
  await picker.selectOption('1')
  await expect.poll(() => host.requests.some((r) => r.path === '/tv/next.mp4')).toBe(true)
})

test('M3U errors and cancellation preserve the current video', async ({ page }) => {
  host.routes.set('/empty.m3u', (_, res) => res.end('#EXTM3U\n# no media'))
  host.routes.set('/big.m3u', (_, res) => res.end('x'.repeat(16 * 1024 * 1024 + 1)))
  host.routes.set('/waiting.m3u', () => {})
  await page.locator('#url-open').click()
  const input = page.locator('#url')
  for (const [path, message] of [
    ['/empty.m3u', 'No playable'],
    ['/big.m3u', '16 MiB'],
  ]) {
    await input.fill(host.url + path)
    await input.press('Enter')
    await expect.poll(() => input.evaluate((el) => el.validationMessage)).toContain(message)
  }
  await input.fill(host.url + '/waiting.m3u')
  await input.press('Enter')
  await expect(page.locator('#url-dialog [type=submit]')).toBeDisabled()
  await page.keyboard.press('Escape')
  await expect(page.locator('#url-dialog')).not.toBeVisible()
  await expect(page.locator('#name')).toHaveText('Night Signal')
  await open(page, '/movie.mp4')
  await expect(page.locator('#state')).toHaveText('paused')
})

test('Rust HLS follows redirects and decrypts byte-ranged AES-128 segments', async ({ page }) => {
  const { createCipheriv } = await import('node:crypto')
  const [first, second] = streamRoutes(host.routes)
  const key = Buffer.alloc(16, 23)
  const encrypt = (data, number) => {
    const iv = Buffer.alloc(16)
    iv.writeUInt32BE(number, 12)
    const cipher = createCipheriv('aes-128-cbc', key, iv)
    return Buffer.concat([cipher.update(data), cipher.final()])
  }
  const a = encrypt(first, 7),
    b = encrypt(second, 8)
  const media = Buffer.concat([a, b])
  host.routes.set('/encrypted.m3u8', (_, res) =>
    res.writeHead(302, { Location: '/cdn/index.m3u8' }).end(),
  )
  host.routes.set('/cdn/index.m3u8', (_, res) =>
    res.end(
      [
        '#EXTM3U',
        '#EXT-X-TARGETDURATION:2',
        '#EXT-X-MEDIA-SEQUENCE:7',
        '#EXT-X-KEY:METHOD=AES-128,URI="key"',
        '#EXTINF:2,',
        '#EXT-X-BYTERANGE:' + a.length + '@0',
        'media',
        '#EXTINF:2,',
        '#EXT-X-BYTERANGE:' + b.length,
        'media',
        '#EXT-X-ENDLIST',
      ].join('\n'),
    ),
  )
  host.routes.set('/cdn/key', (_, res) => res.end(key))
  host.routes.set('/cdn/media', (req, res) => {
    const [start, end] = req.headers.range.slice(6).split('-').map(Number)
    res
      .writeHead(206, {
        'Content-Range': 'bytes ' + start + '-' + end + '/' + media.length,
        'Access-Control-Expose-Headers': 'Content-Range',
      })
      .end(media.subarray(start, end + 1))
  })
  await open(page, '/encrypted.m3u8')
  await expect(page.locator('#state')).toHaveText('paused')
  await toggle(page)
  await expect(page.locator('#current')).toHaveText('0:02')
  expect(host.requests.filter((r) => r.path === '/cdn/key')).toHaveLength(1)
  expect(host.requests.filter((r) => r.path === '/cdn/media').map((r) => r.range)).toEqual([
    'bytes=0-' + (a.length - 1),
    'bytes=' + a.length + '-' + (media.length - 1),
  ])
})

test('HLS plays without a declared bitrate and with an uppercase IV prefix', async ({ page }) => {
  const { createCipheriv } = await import('node:crypto')
  const segments = streamRoutes(host.routes)
  const key = Buffer.alloc(16, 5)
  const iv = Buffer.alloc(16, 0xab)
  segments.forEach((data, index) => {
    const cipher = createCipheriv('aes-128-cbc', key, iv)
    const body = Buffer.concat([cipher.update(data), cipher.final()])
    host.routes.set('/quirks/' + index + '.ts', (_, res) => res.end(body))
  })
  host.routes.set('/quirks/key', (_, res) => res.end(key))
  host.routes.set('/quirks.m3u8', (_, res) =>
    res.end('#EXTM3U\n#EXT-X-STREAM-INF:RESOLUTION=320x180\nquirks/media.m3u8\n'),
  )
  host.routes.set('/quirks/media.m3u8', (_, res) =>
    res.end(
      [
        '#EXTM3U',
        '#EXT-X-TARGETDURATION:2',
        '#EXT-X-KEY:METHOD=AES-128,URI="key",IV=0X' + iv.toString('hex').toUpperCase(),
        '#EXTINF:2,',
        '0.ts',
        '#EXTINF:2,',
        '1.ts',
        '#EXT-X-ENDLIST',
      ].join('\n'),
    ),
  )
  await open(page, '/quirks.m3u8')
  await expect(page.locator('#state')).toHaveText('paused')
  await toggle(page)
  await expect(page.locator('#current')).toHaveText('0:02')
})

test('HLS crosses a segment with extra audio and returns to a single continuous range', async ({
  page,
}) => {
  const segments = streamRoutes(host.routes)
  // Two audio PIDs require the general demuxer. Preserve the same PTS so
  // that selecting the first mix must produce a seamless six-second clip.
  const middle = execFileSync(
    'ffmpeg',
    [
      '-v',
      'error',
      '-copyts',
      '-i',
      'pipe:0',
      '-map',
      '0:v:0',
      '-map',
      '0:a:0',
      '-map',
      '0:a:0',
      '-c',
      'copy',
      '-mpegts_copyts',
      '1',
      '-f',
      'mpegts',
      'pipe:1',
    ],
    { input: segments[1], maxBuffer: 8 * 1024 * 1024 },
  )
  host.routes.set('/vod1.ts', (_, res) => res.end(middle))
  host.routes.set('/mixed.m3u8', (_, res) =>
    res.end(
      '#EXTM3U\n#EXT-X-TARGETDURATION:2\n' +
        [0, 1, 2].map((n) => '#EXTINF:2,\nvod' + n + '.ts\n').join('') +
        '#EXT-X-ENDLIST\n',
    ),
  )
  await open(page, '/mixed.m3u8')
  await expect(page.locator('#state')).toHaveText('paused')
  const video = page.locator('video')
  await expect
    .poll(() =>
      video.evaluate(
        (v) => v.buffered.length === 1 && v.buffered.start(0) < 0.05 && v.buffered.end(0) > 5.8,
      ),
    )
    .toBe(true)
  await toggle(page)
  await expect
    .poll(() => video.evaluate((v) => v.currentTime), { timeout: 10000 })
    .toBeGreaterThan(4.5)
})

test('an unbuffered HLS seek requests the target and can return to the start', async ({ page }) => {
  streamRoutes(host.routes)
  await open(page, '/master.m3u8')
  await expect(page.locator('#state')).toHaveText('paused')
  const go = async (seconds) => {
    await seek(page, seconds)
    await expect
      .poll(() => page.locator('video').evaluate((v) => (v.seeking ? -1 : v.currentTime)))
      .toBeCloseTo(seconds, 1)
  }
  await go(21)
  await toggle(page)
  await expect(page.locator('#current')).toHaveText('0:22')
  await toggle(page)
  await go(0)
  await expect(page.locator('#state')).toHaveText('paused')
  expect(host.requests.some((r) => r.path === '/vod10.ts')).toBe(true)
})

test('reject invalid streaming manifests without issuing segment requests', async ({ page }) => {
  const manifests = [
    ['/invalid.m3u8', '#EXTM3U\n#EXTINF:2,\nfile:///bad.ts\n#EXT-X-ENDLIST'],
    [
      '/protected.mpd',
      `<MPD mediaPresentationDuration="PT6S"><Period>
        <AdaptationSet contentType="video" codecs="avc1.4d401e"><ContentProtection/>
        <SegmentTemplate duration="2" media="$Number$.m4s"/><Representation id="video"/>
        </AdaptationSet></Period></MPD>`,
    ],
    // An answer that is no manifest can be a passing fault of a cache.
    ['/bad.mpd', '<!DOCTYPE MPD><MPD/>'],
    ['/bad.mpd'],
    ['/bad.mpd'],
  ]
  for (const [path, body] of manifests.filter(([, answer]) => answer)) {
    host.routes.set(path, (_, res) => res.end(body))
    await open(page, path)
    await expect(page.locator('#state')).toHaveText('error')
    await expect(page.locator('video')).toHaveCount(0)
  }
  expect(host.requests.map((request) => request.path)).toEqual(manifests.map(([path]) => path))
  await page.locator('#sample').click()
  await expect(page.locator('#state')).toHaveText('paused')
})
