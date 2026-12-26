// Carry out the plan of a download with a server and a folder in memory.
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import test from 'node:test'
import { createServer } from 'vite'

const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, watch: null, hmr: false, ws: false },
  optimizeDeps: { noDiscovery: true },
})
const load = (path) => server.ssrLoadModule('/packages/xvp-web/' + path)
const { default: init, Download, Offline, state_name } = await load('generated/downloads.js')
const { Transfer } = await load('src/transfer.ts')
const { Draft } = await load('src/folder.ts')
const { customized, diskPolicy, mediaRequest, requestPolicy } = await load('src/requests.ts')
const { StoredDownload } = await load('src/downloads.ts')
const { Queue, placed } = await load('src/queue.ts')
const { default: initEngine } = await load('generated/xvp.js')
await server.close()
await init({ module_or_path: await readFile('packages/xvp-web/generated/downloads_bg.wasm') })
await initEngine({ module_or_path: await readFile('packages/xvp-web/generated/xvp_bg.wasm') })
globalThis.location ??= new URL('https://app.test/')
globalThis.document ??= { baseURI: 'https://app.test/' }

/** How much the browser says that it can store. */
let quota = 1e9
navigator.storage = { estimate: async () => ({ quota, usage: 0 }) }

const SITE = 'https://media.test/film/'
const COUNT = 12
const list = Array.from({ length: COUNT }, (_, i) => `#EXTINF:2,\n${i}.ts\n`).join('')
const STREAM = `#EXTM3U\n#EXT-X-TARGETDURATION:2\n${list}#EXT-X-ENDLIST\n`

/** A folder that keeps its files in memory, with the same methods as the real one. */
class Shelf {
  files = new Map()
  drafts = new Map()
  room = Infinity

  draft(name) {
    const blocks = []
    const draft = {
      length: 0,
      write: (block) => {
        if ((this.room -= block.length) < 0) throw new DOMException('Full', 'QuotaExceededError')
        blocks.push(block.slice())
        draft.length += block.length
      },
      finish: async () => {
        this.files.set(name, Buffer.concat(blocks))
        this.drafts.delete(name)
      },
      close() {},
    }
    this.drafts.set(name, draft)
    return Promise.resolve(draft)
  }
  async write(name, body) {
    this.files.set(name, Buffer.from(body))
  }
  async remove(name) {
    this.files.delete(name)
  }
}

/** Answer like a server with one file for each segment. */
function site(t, answer) {
  const asked = []
  t.mock.method(globalThis, 'fetch', async (address, options) => {
    const name = address.replace(SITE, '')
    asked.push({ name, options })
    options.signal.throwIfAborted()
    const response = await answer?.(name, options, asked)
    return response ?? new Response(name === 'list.m3u8' ? STREAM : `segment ${name}`)
  })
  return asked
}

const plan = (shelf, address = SITE + 'list.m3u8') => {
  const state = shelf.files.get(state_name())
  const download =
    (state && Download.read(state)) ?? new Download(address, undefined, [], [], false)
  for (const [name, { length }] of shelf.files) download.found(name, length)
  return download
}

const run = (shelf, { signal = new AbortController().signal, policies, tell = () => {} } = {}) => {
  const all = policies ?? [undefined, undefined, undefined, undefined]
  const plays = async (formats) => new Uint8Array(formats.length).fill(1)
  return new Transfer(plan(shelf), shelf, all, plays, tell).run(signal)
}

test('a stream is stored with at most four requests at a time', async (t) => {
  let running = 0
  let most = 0
  const asked = site(t, async () => {
    most = Math.max(most, ++running)
    await new Promise((resolve) => setTimeout(resolve, 2))
    running--
  })
  const shelf = new Shelf()
  const told = []
  await run(shelf, { tell: (progress) => told.push(progress) })
  assert.equal(most, 4)
  assert.equal(asked.length, COUNT + 1)
  assert.equal(told.at(-1).fraction, 1)
  const offline = Offline.read(shelf.files.get(state_name()))
  assert.equal(offline.protocol(), 'hls')
  const [manifest] = offline.find(SITE + 'list.m3u8', 0).names
  const segments = shelf.files
    .get(manifest)
    .toString()
    .match(/^[^#\n].*$/gm)
  const texts = segments.map((name) => shelf.files.get(name).toString())
  assert.deepEqual(
    texts,
    Array.from({ length: COUNT }, (_, i) => `segment ${i}.ts`),
  )
})

test('what is stored when it stops is not loaded again', async (t) => {
  const stop = new AbortController()
  const asked = site(t, (name) => {
    if (name === '6.ts') stop.abort()
  })
  const shelf = new Shelf()
  await assert.rejects(run(shelf, { signal: stop.signal }), { name: 'AbortError' })
  const stored = [...shelf.files.values()].map(String).filter((body) => body.startsWith('segment'))
  assert.ok(stored.length >= 2 && stored.length < COUNT)
  asked.length = 0
  await run(shelf)
  for (const body of stored)
    assert.ok(!asked.some(({ name }) => 'segment ' + name === body), body + ' came twice')
})

test('an answer with other bytes than the asked ones is never stored', async (t) => {
  const film = Buffer.alloc(3000, 7)
  let wrong = 0
  site(t, (_, { headers }) => {
    const [, first, last] = /bytes=(\d+)-(\d+)/.exec(new Headers(headers).get('Range'))
    const end = Math.min(Number(last), film.length - 1)
    // The first piece comes from another place, and then too short.
    const other = last < film.length && wrong < 2 ? ++wrong : 0
    const body = film.subarray(Number(first), end + (other === 2 ? 0 : 1))
    const place = `bytes ${other === 1 ? 5 : first}-${end}/${film.length}`
    return new Response(body, { status: 206, headers: { 'Content-Range': place } })
  })
  const shelf = new Shelf()
  const download = new Download(SITE + 'film.mp4', undefined, [], [], false)
  const transfer = new Transfer(download, shelf, [undefined], undefined, () => {})
  await transfer.run(new AbortController().signal)
  const offline = Offline.read(shelf.files.get(state_name()))
  const { names, total } = offline.find(SITE + 'film.mp4', 0)
  assert.equal(total, film.length)
  assert.equal(Buffer.concat(names.map((name) => shelf.files.get(name))).compare(film), 0)
  assert.equal(wrong, 2)
})

test('a disk without room ends the download and every request', async (t) => {
  const asked = site(t)
  const shelf = new Shelf()
  shelf.room = 40
  await assert.rejects(run(shelf), { name: 'XvpError', code: 'space' })
  const before = asked.length
  await new Promise((resolve) => setTimeout(resolve, 20))
  assert.equal(asked.length, before)
  shelf.room = Infinity
  await run(shelf)
  assert.ok(Offline.read(shelf.files.get(state_name())))
})

test('a film that is larger than the disk is refused before it is loaded', async (t) => {
  const size = 40 * 1024 * 1024
  site(t, (_, { headers, signal }) => {
    const range = /bytes=(\d+)-(\d+)/.exec(new Headers(headers).get('Range'))
    const [first, last] = [Number(range[1]), Math.min(Number(range[2]), size - 1)]
    // Of a large piece it sends the beginning and then waits.
    const body = new ReadableStream({
      start(stream) {
        stream.enqueue(new Uint8Array(Math.min(last - first + 1, 100000)))
        if (last - first < 100000) return stream.close()
        signal.addEventListener('abort', () => stream.error(signal.reason))
      },
    })
    const place = `bytes ${first}-${last}/${size}`
    return new Response(body, { status: 206, headers: { 'Content-Range': place } })
  })
  quota = size / 2
  t.after(() => (quota = 1e9))
  const download = new Download(SITE + 'film.mp4', undefined, [], [], false)
  const all = [undefined, undefined, undefined, undefined]
  const transfer = new Transfer(download, new Shelf(), all, undefined, () => {})
  await assert.rejects(transfer.run(new AbortController().signal), { code: 'space' })
})

test('live and protected streams say why they are refused', async (t) => {
  const key =
    '#EXT-X-KEY:METHOD=SAMPLE-AES,URI="skd://a",KEYFORMAT="com.apple.streamingkeydelivery"'
  for (const [body, code] of [
    [STREAM.replace('#EXT-X-ENDLIST\n', ''), 'live'],
    [STREAM.replace('#EXTINF', key + '\n#EXTINF'), 'drm'],
  ]) {
    site(t, () => new Response(body))
    await assert.rejects(run(new Shelf()), { name: 'XvpError', code })
    t.mock.restoreAll()
  }
})

test('a request outside of the allowed origins is refused without a try', async (t) => {
  const asked = site(t, (name) =>
    name === 'list.m3u8'
      ? new Response(STREAM.replaceAll(/^(\d+\.ts)/gm, 'https://b.test/$1'))
      : undefined,
  )
  const policy = requestPolicy(new URL(SITE), { allowedOrigins: [] })
  await assert.rejects(run(new Shelf(), { policies: [policy] }), { name: 'XvpError' })
  assert.ok(asked.every(({ name }) => name === 'list.m3u8'))
})

test('the disk answers like a server, and nobody else is asked', async (t) => {
  const asked = site(t)
  const body = new Uint8Array(100).map((_, i) => i)
  const disk = async (address, first, last = 99) =>
    address === SITE + 'film'
      ? { blob: new Blob([body.slice(first, last + 1)]), total: 100 }
      : undefined
  const policy = diskPolicy(new URL(SITE + 'film'), disk)
  assert.ok(customized(policy), 'an element of the browser cannot play it')
  const { signal } = new AbortController()
  const get = async (address, range) => {
    const response = await mediaRequest(address, policy, { signal }, range)()
    const { status, headers } = response
    const bytes = new Uint8Array(await response.arrayBuffer())
    return [status, headers.get('Content-Range'), bytes.length, bytes[0]]
  }
  assert.deepEqual(await get(SITE + 'film'), [200, null, 100, 0])
  assert.deepEqual(await get(SITE + 'film', 'bytes=10-19'), [206, 'bytes 10-19/100', 10, 10])
  assert.deepEqual(await get(SITE + 'film', 'bytes=90-'), [206, 'bytes 90-99/100', 10, 90])
  assert.deepEqual(await get(SITE + 'film', 'bytes=200-'), [416, null, 0, undefined])
  assert.deepEqual(await get(SITE + 'other'), [404, null, 0, undefined])
  assert.equal(asked.length, 0)
})

test('a file gets its name when all of it is written, and a short write is a full disk', async () => {
  const log = []
  let room = 10
  const handle = {
    createSyncAccessHandle: async () => ({
      truncate: () => log.push('truncate'),
      write: (block) => {
        const count = Math.min(room, block.length)
        room -= count
        return count
      },
      flush: () => log.push('flush'),
      close: () => log.push('close'),
    }),
    move: async (_, name) => log.push('move ' + name),
  }
  const folder = {
    getFileHandle: async (name) => {
      log.push('open ' + name)
      return handle
    },
  }
  const draft = await Draft.open(folder, 'a.mp4')
  draft.write(new Uint8Array(8))
  await draft.finish()
  assert.deepEqual(log, ['open _a.mp4', 'truncate', 'flush', 'close', 'move a.mp4'])
  assert.equal(draft.length, 8)
  const next = await Draft.open(folder, 'b.mp4')
  assert.throws(() => next.write(new Uint8Array(8)), { name: 'QuotaExceededError' })
})

test('a title of a queue comes from where its download is when it has its turn', async () => {
  const source = SITE + 'watch'
  const entry = { id: 'film', source, address: source + '?token=1', progress: {} }
  const library = {
    ended: new AbortController().signal,
    requests: { headers: { 'X-Tag': 'film' } },
    changed() {},
    order: () => 0,
    call: async () => {},
  }
  const film = new StoredDownload(library, entry)
  const opened = []
  const queue = new Queue(
    async (item) => {
      const now = placed(item)
      const [, tag] = now.policy.headers[0] ?? []
      opened.push([now.source.href.slice(SITE.length), now.protocol, tag])
    },
    () => false,
  )
  await queue.replace([{ source: film, protocol: 'hls' }])
  // The page renewed its permission.
  library.requests.headers['X-Tag'] = 'again'
  await queue.goTo(0)
  film.move(source + '?token=2')
  await queue.goTo(0)
  film.take({ state: 'complete', protocol: 'dash' })
  await queue.goTo(0)
  await film.remove()
  await queue.goTo(0)
  assert.deepEqual(opened, [
    ['watch?token=1', 'hls', 'film'],
    ['watch?token=1', 'hls', 'again'],
    ['watch?token=2', 'hls', 'again'],
    ['watch', 'dash', undefined],
    ['watch?token=2', 'hls', 'again'],
  ])
})
