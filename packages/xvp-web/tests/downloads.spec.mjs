// Store films and streams, and play them from a server that refuses all. The page takes the
// SDK from its source, for the application in dist/ offers no downloads.
import { createCipheriv } from 'node:crypto'
import { once } from 'node:events'
import { readFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { createServer as createVite } from 'vite'
import { expect, test as base } from './browser.mjs'

// WebKit gives a private window no files, and that is what Playwright opens by default.
const test = base.extend({
  context: async ({ playwright, browserName, context }, use, info) => {
    if (browserName !== 'webkit') return use(context)
    const own = await playwright.webkit.launchPersistentContext(info.outputPath('profile'))
    await use(own)
    // It keeps the files outside of the profile, where a later test on this port would find them.
    for (const page of own.pages())
      await page
        .evaluate(async () => {
          window.downloads?.close()
          const root = await navigator.storage.getDirectory()
          await root.removeEntry('xvp-downloads', { recursive: true })
        })
        .catch(() => {})
    await own.close()
  },
})

const clip = (name) => readFileSync('testdata/stream/' + name)
const FILM = 'samples/night-signal.mp4'
const PIECE = 16 * 1024 * 1024
const PAGE = `<!doctype html><div id="stage" style="width:320px;height:180px"></div>
  <script type="module">
    import * as sdk from '/packages/xvp-web/src/sdk.ts'
    Object.assign(window, sdk)
    window.ready = true
  </script>`

/** The clips of all platforms with a file for each segment, and the picture locked. */
function locked() {
  const files = {}
  const key = Buffer.alloc(16, 23)
  const split = (name, lock) => {
    const list = clip(name + '.m3u8').toString()
    const media = clip(name + '.mp4')
    let number = 0
    const [, size] = /BYTERANGE="(\d+)@0"/.exec(list)
    files[name + '-start.mp4'] = media.subarray(0, Number(size))
    const lines = list
      .replace(/#EXT-X-MAP.*/, `#EXT-X-MAP:URI="${name}-start.mp4"` + (lock ? `\n${lock}` : ''))
      .replace(/#EXT-X-BYTERANGE:(\d+)@(\d+)\n.*/g, (_, length, first) => {
        let part = media.subarray(Number(first), Number(first) + Number(length))
        if (lock) {
          const start = Buffer.alloc(16)
          start.writeUInt32BE(number, 12)
          const cipher = createCipheriv('aes-128-cbc', key, start)
          part = Buffer.concat([cipher.update(part), cipher.final()])
        }
        files[`${name}-${number}.m4s`] = part
        return `${name}-${number++}.m4s`
      })
    files[name + '.m3u8'] = Buffer.from(lines)
  }
  split('low', '#EXT-X-KEY:METHOD=AES-128,URI="key"')
  split('english')
  files.key = key
  files['master.m3u8'] = Buffer.from(
    clip('master.m3u8')
      .toString()
      .split('\n')
      .filter((line) => !/german|high|320x180|SUBTITLES,/i.test(line))
      .join('\n')
      .replace(',SUBTITLES="words"', ''),
  )
  return files
}

const shared = () =>
  Object.fromEntries(
    ['master', 'low', 'high', 'english', 'german', 'words']
      .map((name) => name + '.m3u8')
      .concat(['low.mp4', 'high.mp4', 'english.mp4', 'german.mp4'])
      .concat(['words.vtt', 'manifest.mpd', 'tiles.jpg'])
      .map((name) => [name, clip(name)]),
  )

/** The page, the SDK and the media on one server. */
async function host(files) {
  const media = {
    files,
    /** Every request for media. */
    requests: [],
    /** Whether no media is given out any more. */
    closed: false,
    /** Which requests get no answer until this changes. */
    holds: () => false,
    token: undefined,
  }
  const held = new Set()
  const server = createServer((req, res) => {
    const { pathname, searchParams } = new URL(req.url, 'http://localhost')
    if (pathname === '/') return res.writeHead(200, { 'Content-Type': 'text/html' }).end(PAGE)
    res.setHeader('Access-Control-Allow-Origin', '*')
    if (!pathname.startsWith('/media/')) return vite.middlewares(req, res)
    const name = pathname.slice(7)
    const { range } = req.headers
    const { method } = req
    const request = { name, range, method, tag: req.headers['x-tag'] }
    media.requests.push(request)
    const answer = () => {
      if (media.closed) return res.writeHead(503).end()
      if (media.token && searchParams.get('token') !== media.token) return res.writeHead(403).end()
      const body = media.files[name]
      if (!body) return res.writeHead(404).end()
      const [, first, last] = /^bytes=(\d+)-(\d*)$/.exec(range ?? '') ?? []
      if (!first)
        return res
          .writeHead(200, { 'Content-Length': body.length })
          .end(method === 'HEAD' ? undefined : body)
      const end = Math.min(Number(last || Infinity), body.length - 1)
      const headers = {
        'Content-Length': end - first + 1,
        'Content-Range': `bytes ${first}-${end}/${body.length}`,
      }
      res.writeHead(206, headers).end(body.subarray(Number(first), end + 1))
    }
    if (media.holds(request)) held.add(answer)
    else answer()
  })
  server.listen(0, '127.0.0.1')
  await once(server, 'listening')
  return Object.assign(media, {
    url: 'http://127.0.0.1:' + server.address().port,
    release() {
      media.holds = () => false
      for (const answer of held) answer()
      held.clear()
    },
    close() {
      server.close()
      server.closeAllConnections()
    },
  })
}

let vite
test.beforeAll(async () => {
  vite = await createVite({
    configFile: false,
    server: { middlewareMode: true, watch: null, hmr: false, ws: false },
    optimizeDeps: { noDiscovery: true },
  })
})
test.afterAll(() => vite.close())

let media
const serve = async (files) => (media = await host(files))
test.afterEach(() => media.close())

const visit = async (page) => {
  await page.goto(media.url)
  await page.waitForFunction(() => window.ready)
}

/** What a page sees of all its downloads. */
const list = (page) =>
  page.evaluate(async () => {
    window.downloads ??= await openDownloads()
    return downloads.list.map(({ id, state, progress, bytes, totalBytes, error }) => ({
      id: id.replace(location.origin + '/media/', ''),
      state,
      progress,
      bytes,
      totalBytes,
      error: error && { code: error.code, status: error.status, message: error.message },
    }))
  })

/** Start a download and do not wait for it. */
const add = (page, name, options) =>
  page.evaluate(
    async ([source, wishes]) => {
      window.downloads ??= await openDownloads()
      downloads.add(source, wishes)
    },
    ['/media/' + name, options],
  )

/** Open a second page with the same downloads. */
async function another(context) {
  const other = await context.newPage()
  await visit(other)
  await list(other)
  return other
}

/** Wait for the only download. Returns the code of its error. */
const finished = (page) =>
  page.evaluate(async () => {
    window.downloads ??= await openDownloads()
    return downloads.list[0].finished().then(
      () => 'complete',
      (error) => error.code ?? error.name,
    )
  })

/** Play the only download from a server that refuses everything. */
async function playOffline(page, seconds) {
  media.closed = true
  const before = media.requests.length
  await visit(page)
  expect(await list(page)).toEqual([expect.objectContaining({ state: 'complete', progress: 1 })])
  await page.evaluate(async (startTime) => {
    window.player = await createPlayer(document.querySelector('#stage'))
    player.muted = true
    await player.open(downloads.list[0], { startTime })
    await player.play()
  }, seconds)
  await page.waitForFunction((from) => player.playback.currentTime > from + 0.5, seconds)
  const { shown, late, size } = await page.evaluate(async () => ({
    shown: player.playback.presented,
    late: player.playback.error?.message,
    size: (await player.snapshot()).size,
  }))
  expect(late).toBeUndefined()
  expect(shown).toBeGreaterThan(0)
  expect(size).toBeGreaterThan(0)
  expect(media.requests).toHaveLength(before)
}

test('a film goes on after a reload and plays without its server', async ({ page }) => {
  await serve({ 'film.mp4': readFileSync(FILM) })
  await visit(page)
  // The last piece does not arrive.
  media.holds = ({ range }) => range?.startsWith(`bytes=${2 * PIECE}-`)
  await add(page, 'film.mp4')
  await expect.poll(async () => (await list(page))[0].bytes).toBe(2 * PIECE)
  expect((await list(page))[0]).toMatchObject({
    state: 'running',
    totalBytes: media.files['film.mp4'].length,
  })
  const before = media.requests.length
  await visit(page)
  media.release()
  expect(await finished(page)).toBe('complete')
  // Only what was missing was asked for again.
  const again = media.requests.slice(before).map(({ range }) => range)
  expect(again.filter((range) => range.startsWith(`bytes=${2 * PIECE}-`))).toHaveLength(1)
  expect(again.some((range) => range.startsWith(`bytes=${PIECE}-`))).toBe(false)
  await playOffline(page, 40)
})

for (const name of ['master.m3u8', 'manifest.mpd'])
  test(`a stream from ${name} is stored in one quality and plays without its server`, async ({
    page,
  }) => {
    await serve(shared())
    await visit(page)
    media.holds = (request) => request.name === 'english.mp4'
    await add(page, name, {
      maxHeight: 100,
      audioLanguages: ['en', 'de'],
      subtitleLanguages: ['en'],
    })
    await expect.poll(async () => (await list(page))[0].bytes).toBeGreaterThan(0)
    await visit(page)
    media.release()
    expect(await finished(page)).toBe('complete')
    const names = media.requests.map((request) => request.name)
    expect(names).toContain('low.mp4')
    expect(names).toContain('german.mp4')
    expect(names).not.toContain('high.mp4')
    await playOffline(page, 7)
    const tracks = await page.evaluate(() => player.tracks.list.map(({ kind }) => kind))
    expect(tracks.filter((kind) => kind === 'audio')).toHaveLength(2)
    expect(tracks.filter((kind) => kind === 'video').length).toBeLessThan(2)
    await page.evaluate(() => {
      player.subtitles.select(0)
      player.seek(1.5)
    })
    await page.waitForFunction(() => player.playback.activeCues.length > 0)
    await page.evaluate(() => player.tracks.select('audio', 1))
    await page.waitForFunction(() => player.playback.currentTime > 4)
    expect(await page.evaluate(() => player.playback.error)).toBeUndefined()
    expect(media.requests).toHaveLength(names.length)
  })

test('a stream that is locked with AES-128 plays without its server', async ({ page }) => {
  await serve(locked())
  await visit(page)
  media.holds = ({ name }) => name === 'low-3.m4s'
  await add(page, 'master.m3u8')
  await expect.poll(async () => (await list(page))[0].bytes).toBeGreaterThan(20000)
  const before = media.requests.length
  await visit(page)
  media.release()
  expect(await finished(page)).toBe('complete')
  const again = media.requests.slice(before).map((request) => request.name)
  expect(again).toContain('low-3.m4s')
  expect(again).not.toContain('low-0.m4s')
  await playOffline(page, 7)
})

test('live streams and streams with a licence are refused', async ({ page }) => {
  const files = shared()
  files['live.m3u8'] = Buffer.from(files['low.m3u8'].toString().replace(/#EXT-X-(END|PLAY).*/g, ''))
  const key =
    '#EXT-X-KEY:METHOD=SAMPLE-AES,URI="skd://a",KEYFORMAT="com.apple.streamingkeydelivery"'
  files['drm.m3u8'] = Buffer.from(
    files['low.m3u8'].toString().replace('#EXTINF', key + '\n#EXTINF'),
  )
  await serve(files)
  await visit(page)
  await add(page, 'live.m3u8')
  await add(page, 'drm.m3u8')
  await expect
    .poll(async () => (await list(page)).map(({ state }) => state))
    .toEqual(['error', 'error'])
  const [live, drm] = await list(page)
  expect(live.error).toMatchObject({ code: 'live', message: expect.stringMatching(/live/i) })
  expect(drm.error).toMatchObject({ code: 'drm', message: expect.stringMatching(/licen/i) })
})

test('a full disk stops a download with an error of its own', async ({
  page,
  context,
  browserName,
}) => {
  test.skip(browserName !== 'chromium', 'Only Chrome sets the room of an origin for a test.')
  await serve({ 'film.mp4': readFileSync(FILM) })
  await visit(page)
  const devtools = await context.newCDPSession(page)
  const limit = (quotaSize) =>
    devtools.send('Storage.overrideQuotaForOrigin', { origin: media.url, quotaSize })
  await limit(20 * 1024 * 1024)
  await add(page, 'film.mp4')
  expect(await finished(page)).toBe('space')
  // There is room again, and it goes on.
  await limit()
  await page.evaluate(() => downloads.list[0].resume())
  expect(await finished(page)).toBe('complete')
})

test('a disk that fills up while a stream loads is an error of its own', async ({
  page,
  context,
  browserName,
}) => {
  test.skip(browserName !== 'chromium', 'Only Chrome sets the room of an origin for a test.')
  await serve(locked())
  // Nobody can know that this one is large.
  media.files['low-4.m4s'] = Buffer.alloc(40 * 1024 * 1024)
  await visit(page)
  const devtools = await context.newCDPSession(page)
  await devtools.send('Storage.overrideQuotaForOrigin', {
    origin: media.url,
    quotaSize: 8 * 1024 * 1024,
  })
  await add(page, 'master.m3u8')
  expect(await finished(page)).toBe('space')
})

test('removing a download stops it and frees the disk', async ({ page }) => {
  await serve({ 'film.mp4': readFileSync(FILM) })
  await visit(page)
  media.holds = ({ range }) => range?.startsWith(`bytes=${2 * PIECE}-`)
  await add(page, 'film.mp4')
  await expect.poll(async () => (await list(page))[0].bytes).toBe(2 * PIECE)
  const files = () =>
    page.evaluate(async () => {
      let count = 0
      const look = async (folder) => {
        for await (const handle of folder.values())
          if (handle.kind === 'directory') await look(handle)
          else count++
      }
      await look(await navigator.storage.getDirectory())
      return count
    })
  expect(await files()).toBeGreaterThan(2)
  const ended = await page.evaluate(async () => {
    const [download] = downloads.list
    const done = download.finished().catch((error) => error.name)
    await download.remove()
    return [download.state, downloads.list.length, await done]
  })
  expect(ended).toEqual(['removed', 0, 'AbortError'])
  expect(await files()).toBe(0)
  await visit(page)
  expect(await list(page)).toEqual([])
  // The same one can start again.
  media.release()
  await add(page, 'film.mp4')
  expect(await finished(page)).toBe('complete')
})

test('a paused download stays paused after a reload', async ({ page }) => {
  await serve(locked())
  await visit(page)
  media.holds = ({ name }) => name === 'low-3.m4s'
  await add(page, 'master.m3u8')
  await expect.poll(async () => (await list(page))[0].bytes).toBeGreaterThan(20000)
  await page.evaluate(() => downloads.list[0].pause())
  expect((await list(page))[0].state).toBe('paused')
  await page.evaluate(() => new Promise((resolve) => setTimeout(resolve, 300)))
  await visit(page)
  media.release()
  const before = media.requests.length
  const [{ state, bytes }] = await list(page)
  expect(state).toBe('paused')
  expect(bytes).toBeGreaterThan(20000)
  await page.evaluate(() => new Promise((resolve) => setTimeout(resolve, 300)))
  expect(media.requests).toHaveLength(before)
  await page.evaluate(() => downloads.list[0].resume())
  expect(await finished(page)).toBe('complete')
})

test('a new token goes on with the files that are there', async ({ page }) => {
  await serve(shared())
  media.token = 'one'
  await visit(page)
  media.holds = ({ name }) => name === 'english.mp4'
  await add(page, 'master.m3u8?token=one', { id: 'film', maxHeight: 100 })
  // The manifest gives its files no token, so they are refused.
  expect(await finished(page)).toBe('http')
  expect((await list(page))[0].error.status).toBe(403)
  media.token = undefined
  media.release()
  await add(page, 'master.m3u8?token=two', { id: 'film' })
  expect(await finished(page)).toBe('complete')
  expect(await list(page)).toHaveLength(1)
  await playOffline(page, 3)
})

test('every request of a download carries what the application adds', async ({ page }) => {
  await serve(locked())
  await visit(page)
  await page.evaluate(async () => {
    window.asked = []
    window.downloads = await openDownloads({
      requests: {
        authorize({ url }) {
          asked.push(url)
          return { headers: { 'X-Tag': 'yes' } }
        },
      },
    })
    downloads.add('/media/master.m3u8')
  })
  expect(await finished(page)).toBe('complete')
  expect(media.requests.length).toBeGreaterThan(10)
  expect(media.requests.every(({ tag }) => tag === 'yes')).toBe(true)
  expect(await page.evaluate(() => asked.length)).toBe(media.requests.length)
})

test('a paused download plays from the address that another page has given it', async ({
  page,
  context,
}) => {
  await serve({ 'film.mp4': clip('low.mp4') })
  media.holds = ({ range }) => range === `bytes=0-${PIECE - 1}`
  await visit(page)
  await add(page, 'film.mp4?token=one', { id: 'film' })
  await page.evaluate(() => downloads.list[0].pause())
  const other = await another(context)
  media.token = 'two'
  await add(other, 'film.mp4?token=two', { id: 'film' })
  await expect
    .poll(() =>
      page.evaluate(async () => {
        window.player ??= await createPlayer(document.querySelector('#stage'))
        await player.open(downloads.list[0]).catch(() => {})
        return player.state
      }),
    )
    .toBe('paused')
})

test('two pages load a download once and both have it', async ({ page, context }) => {
  await serve(locked())
  await visit(page)
  media.holds = ({ name }) => name === 'low-3.m4s'
  await add(page, 'master.m3u8')
  await expect.poll(async () => (await list(page))[0].bytes).toBeGreaterThan(20000)
  const other = await context.newPage()
  await visit(other)
  expect((await list(other))[0].state).toBe('waiting')
  media.release()
  expect(await finished(page)).toBe('complete')
  expect(await finished(other)).toBe('complete')
  const names = media.requests.map((request) => request.name)
  expect(names.filter((name) => name === 'low-0.m4s')).toHaveLength(1)
})

test('a pause in one page counts for the other', async ({ page, context }) => {
  await serve(locked())
  await visit(page)
  media.holds = ({ name }) => name === 'low-3.m4s'
  await add(page, 'master.m3u8')
  await expect.poll(async () => (await list(page))[0].bytes).toBeGreaterThan(20000)
  const other = await context.newPage()
  await visit(other)
  await list(other)
  await page.evaluate(() => downloads.list[0].pause())
  await expect.poll(async () => (await list(other))[0].state).toBe('paused')
  media.release()
  await other.evaluate(() => downloads.list[0].resume())
  expect(await finished(other)).toBe('complete')
})

test('a page that pauses while another one waits is paused each time', async ({
  page,
  context,
}) => {
  await serve(locked())
  await visit(page)
  media.holds = ({ name }) => name === 'low-3.m4s'
  await add(page, 'master.m3u8')
  await expect.poll(async () => (await list(page))[0].bytes).toBeGreaterThan(20000)
  const other = await another(context)
  const state = async (from) => (await list(from))[0].state
  // The pages take turns: the one that loads pauses, and the other one waits.
  let [first, second] = [page, other]
  const queues = () =>
    page.evaluate(async () => {
      const { pending } = await navigator.locks.query()
      return pending.some(({ name }) => name.startsWith('xvp-downloads/default/'))
    })
  for (let round = 0; round < 20; round++) {
    await first.evaluate(() => downloads.list[0].pause())
    await expect.poll(() => state(second)).toBe('paused')
    // An error would come late, for the page says at once that it is paused.
    await first.evaluate(() => new Promise((resolve) => setTimeout(resolve, 50)))
    expect((await list(first))[0]).toMatchObject({ state: 'paused', error: undefined })
    ;[first, second] = [second, first]
    await first.evaluate(() => downloads.list[0].resume())
    await expect.poll(() => state(first)).toBe('running')
    await second.evaluate(() => downloads.list[0].resume())
    await expect.poll(queues).toBe(true)
  }
})

test('a page that waits can pause the one that loads', async ({ page, context }) => {
  await serve(locked())
  await visit(page)
  media.holds = ({ name }) => name === 'low-3.m4s'
  await add(page, 'master.m3u8')
  await expect.poll(async () => (await list(page))[0].bytes).toBeGreaterThan(20000)
  const other = await another(context)
  await other.evaluate(() => downloads.list[0].pause())
  await expect.poll(async () => (await list(page))[0].state).toBe('paused')
  const before = media.requests.length
  media.release()
  await page.evaluate(() => new Promise((resolve) => setTimeout(resolve, 300)))
  expect(media.requests).toHaveLength(before)
  await visit(page)
  expect((await list(page))[0].state).toBe('paused')
  await page.evaluate(() => downloads.list[0].resume())
  expect(await finished(page)).toBe('complete')
})

test('a page that opens does not undo a pause', async ({ page, context }) => {
  await serve(locked())
  await visit(page)
  media.holds = ({ name }) => name === 'low-3.m4s'
  await add(page, 'master.m3u8')
  await expect.poll(async () => (await list(page))[0].bytes).toBeGreaterThan(20000)
  const other = await context.newPage()
  await visit(other)
  const waiting = () =>
    page.evaluate(async () => {
      const { pending } = await navigator.locks.query()
      return pending.filter(({ name }) => name === 'xvp-downloads/default').length
    })
  // The pause gets its turn after the other page has read the folder, and before that goes on.
  await page.evaluate(() => {
    const { promise, resolve } = Promise.withResolvers()
    window.release = resolve
    void navigator.locks.request('xvp-downloads/default', () => promise)
  })
  const opened = list(other)
  await expect.poll(waiting).toBe(1)
  await page.evaluate(() => downloads.list[0].pause())
  await expect.poll(waiting).toBe(2)
  await page.evaluate(() => release())
  expect((await opened)[0].state).toBe('waiting')
  await expect.poll(async () => (await list(other))[0].state).toBe('paused')
  expect((await list(page))[0].state).toBe('paused')
})

test('a download that another page removed can begin again', async ({ page, context }) => {
  await serve({ 'film.mp4': clip('low.mp4') })
  await visit(page)
  await add(page, 'film.mp4')
  expect(await finished(page)).toBe('complete')
  const other = await another(context)
  expect((await list(other))[0].state).toBe('complete')
  await other.evaluate(() => downloads.list[0].remove())
  await expect.poll(() => list(page)).toEqual([])
  const before = media.requests.length
  await add(page, 'film.mp4')
  expect(await finished(page)).toBe('complete')
  expect(media.requests.length).toBeGreaterThan(before)
  await other.close()
  await playOffline(page, 3)
})

test('a paused download that another page removes is gone', async ({ page, context }) => {
  await serve(locked())
  await visit(page)
  media.holds = ({ name }) => name === 'low-3.m4s'
  await add(page, 'master.m3u8')
  await expect.poll(async () => (await list(page))[0].bytes).toBeGreaterThan(20000)
  await page.evaluate(() => {
    window.kept = downloads.list[0]
    kept.pause()
  })
  const other = await another(context)
  await other.evaluate(() => downloads.list[0].remove())
  await expect.poll(() => list(page)).toEqual([])
  expect(await page.evaluate(() => (kept.resume(), kept.state))).toBe('removed')
})

test('a new address counts for a page that still has the old one', async ({ page, context }) => {
  await serve({ 'film.mp4': clip('low.mp4') })
  media.token = 'one'
  await visit(page)
  media.holds = () => true
  await add(page, 'film.mp4?token=one', { id: 'film' })
  await expect.poll(async () => (await list(page))[0].state).toBe('running')
  const other = await another(context)
  media.token = 'two'
  // The other page loads with the new address, although it was never told there.
  await page.evaluate(() => {
    downloads.add('/media/film.mp4?token=two', { id: 'film' })
    return new Promise((resolve) => setTimeout(resolve, 300))
  })
  await page.close()
  media.release()
  expect(await finished(other)).toBe('complete')
  await playOffline(other, 3)
})

test('a page adds what another one has already', async ({ page, context }) => {
  await serve(locked())
  await visit(page)
  await list(page)
  const other = await another(context)
  media.holds = ({ name }) => name === 'low-3.m4s'
  await add(page, 'master.m3u8?token=one', { id: 'film' })
  await expect.poll(async () => (await list(page))[0].bytes).toBeGreaterThan(20000)
  await add(other, 'master.m3u8?token=two', { id: 'film' })
  media.release()
  expect(await finished(other)).toBe('complete')
  expect(await finished(page)).toBe('complete')
  const names = media.requests.map((request) => request.name)
  expect(names.filter((name) => name === 'low-0.m4s')).toHaveLength(1)
  // It keeps the address that it began with.
  const source = await other.evaluate(() => downloads.list[0].source)
  expect(source).toMatch(/one$/)
  media.closed = true
  const duration = await other.evaluate(async () => {
    window.player = await createPlayer(document.querySelector('#stage'))
    await player.open(downloads.list[0])
    return player.playback.duration
  })
  expect(duration).toBeCloseTo(12, 0)
})

test('a damaged download does not keep the others away', async ({ page }) => {
  await serve({ 'film.mp4': clip('low.mp4'), 'other.mp4': clip('low.mp4') })
  await visit(page)
  await add(page, 'other.mp4')
  expect(await finished(page)).toBe('complete')
  await page.evaluate(async () => {
    downloads.close()
    const root = await navigator.storage.getDirectory()
    const [library] = await Array.fromAsync(
      (await root.getDirectoryHandle('xvp-downloads')).values(),
    )
    const [folder] = await Array.fromAsync(library.values())
    await folder.removeEntry('_entry')
    await folder.getFileHandle('_entry', { create: true })
    window.downloads = undefined
  })
  expect(await list(page)).toEqual([])
  await add(page, 'film.mp4')
  expect(await finished(page)).toBe('complete')
  await playOffline(page, 3)
})

test('downloads open while another page adds and removes some', async ({ page, context }) => {
  await serve({ 'film.mp4': clip('low.mp4') })
  await visit(page)
  await list(page)
  const other = await context.newPage()
  await visit(other)
  await page.evaluate(() => {
    window.busy = (async () => {
      for (let i = 0; !window.enough; i++) {
        const download = downloads.add('/media/film.mp4', { id: 'film ' + (i % 5) })
        await download.finished()
        await download.remove()
      }
    })()
  })
  const failures = await other.evaluate(async () => {
    const messages = []
    for (let i = 0; i < 100; i++)
      await openDownloads().then(
        (downloads) => downloads.close(),
        (error) => messages.push(error.message),
      )
    return messages
  })
  expect(failures).toEqual([])
  await page.evaluate(() => {
    window.enough = true
    return busy
  })
})

test('settings that are wrong are refused before anything is stored', async ({ page }) => {
  await serve({ 'film.mp4': clip('low.mp4') })
  await visit(page)
  const errors = await page.evaluate(async () => {
    const wrong = { timeoutMs: 0 }
    const first = await openDownloads({ requests: wrong }).catch((error) => error.name)
    // This one is wrong only for media that is on the mirror itself.
    const requests = { adaptiveMirrorOrigin: location.origin }
    window.downloads = await openDownloads({ requests })
    try {
      downloads.add('/media/film.mp4')
    } catch (error) {
      return [first, error.name, downloads.list.length]
    }
  })
  expect(errors).toEqual(['RangeError', 'TypeError', 0])
  await visit(page)
  expect(await list(page)).toEqual([])
})

test('nobody waits for ever for a download', async ({ page }) => {
  await serve(shared())
  await visit(page)
  media.holds = () => true
  await add(page, 'master.m3u8')
  const names = await page.evaluate(async () => {
    const [download] = downloads.list
    const name = (error) => error.name
    const stop = new AbortController()
    const left = download.finished({ signal: stop.signal }).catch(name)
    const closed = download.finished().catch(name)
    stop.abort()
    const first = await left
    downloads.close()
    return [first, await closed, await download.finished().catch(name)]
  })
  expect(names).toEqual(['AbortError', 'AbortError', 'AbortError'])
})

test('removing in one page ends the download in the other', async ({ page, context }) => {
  await serve(locked())
  await visit(page)
  media.holds = ({ name }) => name === 'low-3.m4s'
  await add(page, 'master.m3u8')
  await expect.poll(async () => (await list(page))[0].bytes).toBeGreaterThan(20000)
  const other = await context.newPage()
  await visit(other)
  await list(other)
  await other.evaluate(() => downloads.list[0].remove())
  await expect.poll(() => list(page)).toEqual([])
})

test('a page that loses its network waits and goes on when it is back', async ({
  page,
  context,
}) => {
  await serve(locked())
  await visit(page)
  await list(page)
  await context.setOffline(true)
  await page.evaluate(() => {
    window.states = []
    downloads.on('change', ({ download: { state } }) => {
      if (states.at(-1) !== state) states.push(state)
    })
  })
  await add(page, 'master.m3u8')
  await page.waitForFunction(() => states.join() === 'waiting,running,waiting', null, {
    timeout: 20000,
  })
  await context.setOffline(false)
  expect(await finished(page)).toBe('complete')
})

test('a film from another origin that hides its length is stored', async ({ page }) => {
  await serve({ 'film.mp4': clip('low.mp4') })
  await visit(page)
  const code = await page.evaluate(async () => {
    window.downloads = await openDownloads()
    const source = location.origin.replace('127.0.0.1', 'localhost') + '/media/film.mp4'
    return downloads
      .add(source)
      .finished()
      .catch((error) => error.code)
  })
  expect(code).toBeUndefined()
  expect(media.requests.filter(({ method }) => method === 'HEAD')).toHaveLength(1)
  await playOffline(page, 3)
})

test('a queue and the finished player take a download', async ({ page }) => {
  await serve(shared())
  await visit(page)
  await add(page, 'master.m3u8')
  expect(await finished(page)).toBe('complete')
  media.closed = true
  const before = media.requests.length
  await page.evaluate(async () => {
    window.player = await createPlayer(document.querySelector('#stage'))
    await player.queue.replace([{ source: downloads.list[0] }])
    await import('/packages/xvp-web/src/ui/player.ts')
    const element = document.createElement('xvp-player')
    document.body.append(element)
    element.muted = true
    element.open({ source: downloads.list[0] })
    window.element = element
    await element.play()
  })
  await page.waitForFunction(() => element.currentTime > 0.3)
  expect(await page.evaluate(() => player.playback.duration)).toBeCloseTo(12, 0)
  expect(media.requests).toHaveLength(before)
})

/** Go to the next title of the queue, and wait until it moves. */
const next = async (page) => {
  await page.evaluate(async () => {
    await player.queue.next()
    await player.play()
  })
  await page.waitForFunction(() => player.currentTime > 0.3)
}

test('a title of a queue plays from the disk as soon as it is complete, and not once it is gone', async ({
  page,
}) => {
  await serve({ 'one.mp4': clip('low.mp4'), 'two.mp4': clip('low.mp4') })
  await visit(page)
  media.holds = ({ name }) => name === 'two.mp4'
  await add(page, 'two.mp4')
  await page.evaluate(async () => {
    window.player = await createPlayer(document.querySelector('#stage'))
    player.muted = true
    await player.queue.replace([{ source: '/media/one.mp4' }])
    player.queue.append({ source: downloads.list[0] })
    player.queue.append({ source: downloads.list[0] })
  })
  media.release()
  expect(await finished(page)).toBe('complete')
  media.closed = true
  const before = media.requests.length
  await next(page)
  expect(media.requests).toHaveLength(before)
  await page.evaluate(() => downloads.list[0].remove())
  media.closed = false
  await next(page)
  expect(await page.evaluate(() => player.queue.index)).toBe(2)
  expect(media.requests.length).toBeGreaterThan(before)
})

test('what is ready of the next title is let go once its download is complete', async ({
  page,
}) => {
  await serve({ 'one.mp4': clip('low.mp4'), 'two.mp4': readFileSync(FILM) })
  await visit(page)
  // The download asks for larger pieces than the player.
  const loads = ({ range }) => range === `bytes=0-${PIECE - 1}`
  media.holds = loads
  await add(page, 'two.mp4')
  await expect.poll(() => media.requests.some(loads)).toBe(true)
  const played = () =>
    media.requests.filter(
      (request) => request.name === 'two.mp4' && request.range === 'bytes=0-8388607',
    )
  await page.evaluate(async () => {
    window.player = await createPlayer(document.querySelector('#stage'))
    player.muted = true
    await player.queue.replace([{ source: '/media/one.mp4' }, { source: downloads.list[0] }])
    await player.play()
  })
  await expect.poll(() => played().length).toBe(1)
  media.release()
  expect(await finished(page)).toBe('complete')
  expect(await page.evaluate(() => player.queue.index)).toBe(0)
  media.closed = true
  const before = media.requests.length
  await page.waitForFunction(() => player.queue.index === 1 && player.currentTime > 0.3, null, {
    timeout: 20_000,
  })
  await page.evaluate(() => player.seek(30))
  await page.waitForFunction(() => player.currentTime > 30.3)
  expect(media.requests).toHaveLength(before)
})

test('a page without HTTPS hears that it cannot store anything', async ({ page }) => {
  await serve({})
  await page.route('http://insecure.test/**', async (route) => {
    const url = route.request().url().replace('http://insecure.test', media.url)
    // Firefox forwards the original Host to the local module server.
    const response = await route.fetch({ url, headers: { host: new URL(url).host } })
    await route.fulfill({ response })
  })
  await page.goto('http://insecure.test/')
  await page.waitForFunction(() => window.ready)
  const code = await page.evaluate(() => openDownloads().catch((error) => error.code))
  expect(code).toBe('unsupported')
})

test('a download refuses settings that it cannot follow', async ({ page }) => {
  await serve(shared())
  await visit(page)
  await add(page, 'master.m3u8')
  expect(await finished(page)).toBe('complete')
  const errors = await page.evaluate(async () => {
    window.player = await createPlayer(document.querySelector('#stage'))
    const names = []
    for (const options of [{ requests: {} }, { output: 'browser' }])
      names.push(await player.open(downloads.list[0], options).catch((error) => error.name))
    for (const options of [{ maxHeight: 0 }, { id: '' }])
      try {
        downloads.add('/media/a.mp4', options)
      } catch (error) {
        names.push(error.name)
      }
    return names
  })
  expect(errors).toEqual(['TypeError', 'TypeError', 'RangeError', 'TypeError'])
})
