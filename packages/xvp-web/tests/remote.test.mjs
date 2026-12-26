import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import test from 'node:test'
import { createServer } from 'vite'

const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, watch: null, hmr: false, ws: false },
  optimizeDeps: { noDiscovery: true },
})
const { default: init } = await server.ssrLoadModule('/packages/xvp-web/generated/xvp.js')
const { RemoteBytes } = await server.ssrLoadModule('/packages/xvp-web/src/remote.ts')
await server.close()
await init({ module_or_path: await readFile('packages/xvp-web/generated/xvp_bg.wasm') })

const BLOCK = 256 * 1024
const film = Uint8Array.from({ length: 40 * BLOCK }, (_, i) => (i * 31 + (i >> 8) * 17) % 251)

/** A server that sends a block at a time, a long answer slower than a short one. It
 * refuses a range that starts in one of the `refused` blocks. */
function serve(t, refused = []) {
  const ranges = []
  t.mock.method(globalThis, 'fetch', async (_, { headers, signal }) => {
    const [, from, to] = /bytes=(\d+)-(\d+)/.exec(new Headers(headers).get('range')).map(Number)
    ranges.push([from / BLOCK, (to + 1) / BLOCK])
    if (refused.includes(from / BLOCK))
      return new Response(null, { status: 503, headers: { 'retry-after': '1' } })
    let at = from
    const body = new ReadableStream(
      {
        async pull(controller) {
          await new Promise((done) => setTimeout(done, to - from > BLOCK ? 40 : 5))
          if (signal.aborted) return controller.error(signal.reason)
          controller.enqueue(film.slice(at, (at = Math.min(at + BLOCK, to + 1))))
          if (at > to) controller.close()
        },
      },
      { highWaterMark: 0 },
    )
    const length = String(to + 1 - from)
    const range = `bytes ${from}-${to}/${film.length}`
    const answer = { 'content-range': range, 'content-length': length }
    return new Response(body, { status: 206, headers: answer })
  })
  return ranges
}

/** Pictures come from block 10 on in one long answer. Subtitles took block 14 out of its way
 * meanwhile. Then a key frame needs the blocks 13 to 15. */
async function keyFrame() {
  const file = new RemoteBytes('https://example.com/film.mkv', film.length)
  const signal = AbortSignal.timeout(5000)
  const probe = file.reader()
  await probe.read(0, 1000, signal)
  probe.close()
  const video = file.reader()
  const text = file.reader(false)
  await video.read(10 * BLOCK, 1000, signal)
  await text.read(14 * BLOCK, 1000, signal)
  await video.read(11 * BLOCK, 1000, signal)
  await video.read(12 * BLOCK, 1000, signal)
  try {
    return await video.read(13 * BLOCK + 7, 2.5 * BLOCK, signal)
  } finally {
    file.close()
  }
}

test('a reader gets what an answer left out because another one was faster', async (t) => {
  const ranges = serve(t)
  const bytes = await keyFrame()
  // The long answer had promised block 15, and ended at block 14.
  assert.ok(ranges.some(([from, to]) => from < 14 && to > 15))
  const place = 13 * BLOCK + 7
  assert.equal(Buffer.compare(bytes, film.subarray(place, place + 2.5 * BLOCK)), 0)
})

test('a reader hears why the server refuses what an answer left out', async (t) => {
  serve(t, [15])
  await assert.rejects(keyFrame(), { status: 503 })
})

/** The first block of the film at which nothing is missing any more, for a player that is
 * slower than the server. Subtitles stay at the start. */
async function loadedAt(t, blocks, end) {
  serve(t)
  const file = new RemoteBytes('https://example.com/film.mkv', film.length)
  t.after(() => file.close())
  // Twelve seconds are 16 blocks, so the film takes half a minute.
  file.budget((16 * BLOCK) / 12)
  if (end) file.ends(end)
  const signal = AbortSignal.timeout(20_000)
  const video = file.reader()
  const text = file.reader(false)
  await text.read(0, 1000, signal)
  const states = []
  for (let block = 0; block < blocks; block++) {
    await video.read(block * BLOCK, BLOCK, signal)
    await new Promise((done) => setTimeout(done, 100))
    states.push(file.loaded)
  }
  const first = states.indexOf(true)
  assert.ok(first < 0 || states.slice(first).every(Boolean))
  return first
}

test('a film is loaded once its last block is here, and not while its window rests', async (t) => {
  const first = await loadedAt(t, 40)
  assert.ok(first >= 24 && first < 39, `Loaded at block ${first}`)
})

test('a film does not wait for the index behind it', async (t) => {
  const first = await loadedAt(t, 20, 19.5 * BLOCK)
  assert.ok(first >= 4 && first < 19, `Loaded at block ${first}`)
})

/** Two readers follow the first answer, which the page asked for before anybody knew what is
 * in the film. Then both jump to block 12, one after the other. */
async function jump(t) {
  const file = new RemoteBytes('https://example.com/film.mp4', film.length)
  t.after(() => file.close())
  const signal = AbortSignal.timeout(5000)
  const start = { at: 0, ended: false }
  const body = new ReadableStream(
    {
      async pull(controller) {
        await new Promise((done) => setTimeout(done, 20))
        if (!start.ended) controller.enqueue(film.slice(start.at, (start.at += BLOCK / 4)))
      },
      cancel() {
        start.ended = true
      },
    },
    { highWaterMark: 0 },
  )
  void file.follow(body, 32 * BLOCK)
  const probe = file.reader()
  await probe.read(0, 1000, signal)
  const video = file.reader()
  const sound = file.reader()
  await Promise.all([video.read(0, 1000, signal), sound.read(BLOCK, 1000, signal)])
  probe.close()
  // One reader waits at the new place already when the other one leaves the old place.
  const place = 12 * BLOCK
  const reads = [video.read(place, 1000, signal), sound.read(place + 5000, 1000, signal)]
  const early = start.ended
  const [pictures] = await Promise.all(reads)
  assert.equal(Buffer.compare(pictures, film.subarray(place, place + 1000)), 0)
  return { start, early }
}

test('a jump ends the answer that another one has overtaken', async (t) => {
  const ranges = serve(t)
  const { start, early } = await jump(t)
  assert.equal(early, false, 'The new request has brought nothing yet')
  assert.ok(start.ended, 'The start goes on, and takes its share of the connection')
  assert.ok(start.at < 5 * BLOCK)
  assert.equal(ranges[0][0], 12)
})

test('the older answer helps out if the server refuses the new request', async (t) => {
  serve(t, [12])
  const { start } = await jump(t)
  assert.ok(start.at > 12 * BLOCK)
})
