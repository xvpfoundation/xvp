import assert from 'node:assert/strict'
import { getEventListeners, once } from 'node:events'
import { readFile } from 'node:fs/promises'
import test from 'node:test'
import { setTimeout as pause } from 'node:timers/promises'
import { setFlagsFromString } from 'node:v8'
import { runInNewContext } from 'node:vm'
import { createServer } from 'vite'

const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, watch: null, hmr: false, ws: false },
  optimizeDeps: { noDiscovery: true },
})
const load = (path) => server.ssrLoadModule('/packages/xvp-web/' + path)
const { default: init } = await load('generated/xvp.js')
const { Beginning, PieceClock } = await load('src/fragment.ts')
const { EngineHost } = await load('src/engine-host.ts')
const { TextMenu } = await load('src/text-menu.ts')
const { MediaOutput } = await load('src/media-source.ts')
const { BroadcastReader } = await load('src/engine-text.ts')
const { Captions } = await load('src/captions.ts')
const { MediaError, NeedsFFmpeg } = await load('src/codecs.ts')
await server.close()
await init({ module_or_path: await readFile('packages/xvp-web/generated/xvp_bg.wasm') })
globalThis.HTMLMediaElement ??= { HAVE_FUTURE_DATA: 3 }

function box(name, payload, extended = false) {
  const size = extended ? 16 : 8
  const bytes = Buffer.alloc(size + payload)
  bytes.writeUInt32BE(extended ? 1 : bytes.length)
  bytes.write(name, 4)
  if (extended) bytes.writeBigUInt64BE(BigInt(bytes.length), 8)
  return bytes
}
const piece = Buffer.concat([box('styp', 4), box('moof', 1), box('mdat', 3, true)])

/** The smallest media there is, with a name to know it by. */
function named(name) {
  const bytes = box('free', name.length)
  bytes.write(name, 8)
  return bytes
}
const nameOf = (bytes) => Buffer.from(bytes).toString('latin1', 8)
const serve = (manifest) => (path) => (path === 'film' ? manifest : named(path))

/** An output that takes everything and remembers what it got. `answer` gives the
 * bytes of an address or throws. */
function simulate(t, answer, options) {
  const stop = new AbortController()
  t.after(() => stop.abort())
  const { signal } = stop
  const video = Object.assign(new EventTarget(), {
    paused: true,
    currentTime: 0,
    playbackRate: 1,
    defaultPlaybackRate: 1,
    readyState: 3,
    buffered: { length: 0 },
  })
  const seen = { asked: [], notes: [], appended: [], durations: [], cleared: [], emptied: [] }
  const fetched = async (address, note) => {
    const path = new URL(address).pathname.slice(1)
    seen.asked.push(path)
    if (note) seen.notes.push(note)
    await pause(0)
    signal.throwIfAborted()
    return { url: address, bytes: Uint8Array.from(Buffer.from(answer(path))) }
  }
  const output = {
    signal,
    video,
    hdr: false,
    begun: [],
    text: new TextMenu(signal),
    opened: async () => {},
    position: () => video.currentTime,
    surface: () => 0,
    overload: () => 0,
    has_keys: () => false,
    supported: () => true,
    preference: () => -1,
    held: () => new Float64Array(),
    request: (address, _first, _limit, _watch, { note } = {}) => fetched(address, note),
    mediaResource: (address, _first, _limit, _watch, note) => fetched(address, note),
    fragment(address, _first, _limit, _watch, note) {
      const whole = fetched(address, note).then(({ bytes }) => bytes)
      whole.catch(() => {})
      const finish = async (track, mime, shift) =>
        this.append(track, mime, await whole, shift, false)
      return { elapsed: 5, head: () => whole, whole: () => whole, finish }
    },
    prepare() {},
    rendition() {},
    selected() {},
    replay() {},
    startAt: (seconds) => (video.currentTime = seconds),
    interrupt() {},
    discontinuity() {},
    mended: () => false,
    textChanged() {},
    subtitle(label, _language, _codec, _forced, plan) {
      this.text.tracks.push({ index: this.text.tracks.length, label })
      this.text.plans.push(plan)
    },
    duration(seconds) {
      this.presentationDuration = seconds
      seen.durations.push(seconds)
    },
    empty: async (track) => void seen.emptied.push(track),
    clear: async (...range) => void seen.cleared.push(range),
    append: async (track, _mime, bytes, shift, header) =>
      void seen.appended.push([track, nameOf(bytes), shift, header]),
    end: () => (seen.ended = true),
  }
  const host = new EngineHost(output, video, options)
  return { host, output, seen, video, stop }
}

async function until(condition) {
  for (let left = 400; !condition(); left--) {
    assert.ok(left, 'It never happened.')
    await pause(5)
  }
}

const film = `<MPD mediaPresentationDuration="PT6S"><Period>
<AdaptationSet mimeType="video/mp4" codecs="avc1.42E01E"><SegmentTemplate duration="2"
  initialization="v" media="v$Number$"/><Representation bandwidth="1000"/></AdaptationSet>
<AdaptationSet mimeType="audio/mp4" codecs="mp4a.40.2"><SegmentTemplate duration="2"
  initialization="a" media="a$Number$"/><Representation bandwidth="100"/></AdaptationSet>
</Period></MPD>`

test('the engine hears how long a server took to answer', async (t) => {
  const { host, output } = simulate(t, serve(film))
  const { mediaResource } = output
  output.mediaResource = async (address, first, limit, watch, note) => {
    await pause(40)
    watch.expect(null)
    await pause(20)
    return mediaResource(address, first, limit, watch, note)
  }
  const { engine } = host
  const stored = engine.stored.bind(engine)
  const times = []
  engine.stored = (...answer) => {
    times.push(answer.slice(2, 4))
    stored(...answer)
  }
  host.play('https://media.test/film').catch(() => {})
  await until(() => times.length > 2)
  // The picture arrives in pieces here, and the sound at once.
  const slow = times.filter(([all]) => all > 50)
  assert.ok(slow.length)
  for (const [all, wait] of slow) assert.ok(wait > 35 && all - wait > 15, `${wait} of ${all}`)
})

test('a seek into media that is here is not short of media', async (t) => {
  const { host, video } = simulate(t, serve(film))
  const { engine } = host
  let starved = 0
  engine.starved = () => starved++
  host.play('https://media.test/film').catch(() => {})
  video.buffered = { length: 1, start: () => 2, end: () => 6 }
  const waits = [
    [3, true, 0],
    [3, false, 1],
    [1, true, 1],
  ]
  for (const [at, seeking, times] of waits) {
    Object.assign(video, { currentTime: at, seeking })
    starved = 0
    video.dispatchEvent(new Event('waiting'))
    assert.equal(starved, times, `${at} ${seeking}`)
  }
})

test('a film reaches both outputs once, in order and after its setups', async (t) => {
  const { host, seen } = simulate(t, serve(film))
  host.play('https://media.test/film').catch(() => {})
  await until(() => seen.ended)
  assert.deepEqual(seen.durations, [6])
  for (const [track, name] of ['v', 'a'].entries()) {
    const got = seen.appended.filter(([number]) => number === track)
    assert.deepEqual(
      got.map(([, bytes, shift, header]) => [bytes, shift, header]),
      [
        [name, 0, true],
        [name + 1, 0, false],
        [name + 2, 0, false],
        [name + 3, 0, false],
      ],
    )
  }
  assert.equal(new Set(seen.asked).size, seen.asked.length)
  // What an application's server learns about each request.
  const video = seen.notes.find((note) => note.object === 'v')
  assert.deepEqual([video.bitrate, video.seconds, video.top], [1000, 2, 1000])
})

test('someone who watches at 2x gets twice as much ahead', async (t) => {
  const { host, seen, video } = simulate(t, serve(film.replace('PT6S', 'PT60S')))
  const pictures = () => seen.appended.filter(([track, , , header]) => !track && !header).length
  host.play('https://media.test/film').catch(() => {})
  await until(() => pictures() === 8)
  await pause(50)
  assert.equal(pictures(), 8, 'sixteen seconds are enough at the usual rate')
  // What catches up with a live stream is not a wish of the viewer.
  video.playbackRate = 1.05
  video.dispatchEvent(new Event('ratechange'))
  await pause(50)
  assert.equal(pictures(), 8)
  video.playbackRate = video.defaultPlaybackRate = 2
  video.dispatchEvent(new Event('ratechange'))
  await until(() => pictures() === 16)
  await pause(50)
  assert.equal(pictures(), 16)
})

test('another language replaces the sound and nothing else', async (t) => {
  const german = film.replace(
    '</Period>',
    `<AdaptationSet mimeType="audio/mp4" lang="de" codecs="mp4a.40.2"><SegmentTemplate duration="2"
      initialization="g" media="g$Number$"/><Representation bandwidth="100"/></AdaptationSet></Period>`,
  )
  const { host, output, seen } = simulate(t, serve(german))
  host.play('https://media.test/film').catch(() => {})
  await until(() => seen.ended)
  // Every session starts with an empty output.
  assert.deepEqual(seen.cleared.splice(0), [[0, Infinity]])
  const before = seen.asked.length
  output.chosen(1, 1)
  await until(() => seen.appended.at(-1)[1] === 'g3')
  assert.deepEqual(seen.asked.slice(before).sort(), ['g', 'g1', 'g2', 'g3'])
  assert.deepEqual([seen.emptied, seen.cleared], [[1], []])
})

test('sound inside the video is hidden only from a film with sound of its own', async (t) => {
  // A setup and two segments, each with picture and sound.
  const bytes = await readFile('crates/xvp-core/tests/damaged/samples/pieces.mp4')
  const parts = { v: [0, 1239], v1: [1239, 4373], v2: [4373, 8254] }
  const manifest = film.replace('PT6S', 'PT4S').replace('avc1.42E01E', 'avc1.42E01E,mp4a.40.2')
  const alone = manifest.replace(/<AdaptationSet mimeType="audio.*AdaptationSet>/s, '')
  const count = (text, name) => text.split(name).length - 1
  for (const [text, tracks] of [
    [manifest, 1],
    [alone, 2],
  ]) {
    const answer = (path) => (path in parts ? bytes.subarray(...parts[path]) : serve(text)(path))
    const { host, output, seen } = simulate(t, answer)
    const got = []
    const { append } = output
    output.append = async (track, mime, media, ...rest) => {
      if (!track) got.push([mime, Buffer.from(media).toString('latin1')])
      return append(track, mime, media, ...rest)
    }
    const { engine } = host
    const stored = engine.stored.bind(engine)
    const loaded = []
    engine.stored = (id, media, ...rest) => {
      loaded.push([media, media.slice()])
      stored(id, media, ...rest)
    }
    host.play('https://media.test/film').catch(() => {})
    await until(() => seen.ended)
    assert.equal(got.length, 3)
    // A queue keeps what it loaded ahead, and opens it again.
    for (const [now, before] of loaded) assert.deepEqual(now, before)
    for (const [mime] of got) assert.equal(mime.includes('mp4a'), tracks === 2, mime)
    const [setup, ...segments] = got.map(([, media]) => media)
    assert.deepEqual([count(setup, 'trak'), count(setup, 'trex')], [tracks, tracks])
    for (const media of segments) assert.equal(count(media, 'traf'), tracks)
    // Nothing moves, because the lists of the pictures say where they are.
    assert.deepEqual(
      [setup, ...segments].map((media) => media.length),
      [1239, 3134, 3881],
    )
  }
})

test('a jump during another one counts, even before the browser reports it', async (t) => {
  const { host, output, seen, video } = simulate(t, serve(film))
  host.play('https://media.test/film').catch(() => {})
  await until(() => seen.ended)
  seen.ended = false
  seen.appended.length = 0
  let emptied
  output.clear = () => new Promise((resolve) => (emptied = resolve))
  video.currentTime = 2.5
  output.relocated()
  await until(() => emptied)
  video.currentTime = 4.5
  // What the element reports before it has moved is about the old place.
  video.dispatchEvent(new Event('timeupdate'))
  output.clear = async () => {}
  emptied()
  await until(() => seen.ended)
  assert.equal(video.currentTime, 4.5)
  const media = seen.appended.filter(([, , , header]) => !header).map(([, bytes]) => bytes)
  assert.deepEqual(media.sort(), ['a3', 'v3'])
})

test('no segment stays in memory once an output has it', async (t) => {
  setFlagsFromString('--expose-gc')
  const collect = runInNewContext('gc')
  const { host, output, seen } = simulate(t, serve(film))
  const all = []
  const { fragment } = output
  // The first piece gets to the output long before the last.
  output.fragment = function (...args) {
    const { whole, ...rest } = fragment.apply(this, args)
    const later = async () => {
      const bytes = await whole()
      await until(() => seen.appended.some(([, name]) => name === nameOf(bytes)))
      all.push(new WeakRef(bytes))
      return bytes
    }
    return { ...rest, whole: later }
  }
  host.play('https://media.test/film').catch(() => {})
  await until(() => seen.ended && all.length === 3)
  const left = () => {
    collect()
    return all.filter((bytes) => bytes.deref()).length
  }
  await until(() => !left())
})

test('a fragment goes on only behind the same beginning', () => {
  const begun = new Beginning(0, 0)
  assert.ok(begun.fits(Uint8Array.of()))
  begun.add(Uint8Array.of(1, 2))
  begun.add(Uint8Array.of(3))
  assert.equal(begun.length, 3)
  assert.ok(begun.fits(Uint8Array.of(1, 2, 3)))
  assert.ok(begun.fits(Uint8Array.of(1, 2, 3, 4)))
  assert.ok(!begun.fits(Uint8Array.of(1, 2)))
  assert.ok(!begun.fits(Uint8Array.of(1, 2, 4, 4)))
  assert.ok(!begun.fits(Uint8Array.of(0, 2, 3, 4)))
})

test('pictures that came anew are decoded from where the viewer is', async (t) => {
  const { host, output, seen, video } = simulate(t, serve(film))
  const from = []
  let torn = true
  // The output says so once, behind the first media.
  output.mended = (track) => {
    const now = torn && !track
    if (now) torn = false
    return now
  }
  output.startAt = (seconds) => from.push(seconds)
  video.currentTime = 0.75
  host.play('https://media.test/film').catch(() => {})
  await until(() => seen.ended)
  assert.deepEqual(
    from.filter((seconds) => seconds === 0.75),
    [0.75],
  )
})

test('the page hears what the manifest says about the stream and its moments', async (t) => {
  globalThis.MediaSource ??= class extends Blob {}
  const connection = new AbortController()
  t.after(() => connection.abort())
  const { signal } = connection
  const nothing = () => {}
  const video = Object.assign(new EventTarget(), { currentTime: 0 })
  const page = new MediaOutput(video, signal, nothing, nothing)
  /** Play this with the output of a test, which passes on what the page hears. */
  const play = (answer, options) => {
    const { host, output, seen } = simulate(t, answer, options)
    seen.licences = []
    for (const name of ['announce', 'about', 'rendition'])
      output[name] = (...all) => page[name](...all)
    output.has_keys = () => options !== undefined
    output.licence = (data) => seen.licences.push(Buffer.from(data).toString('hex'))
    host.play('https://media.test/film').catch(nothing)
    return seen
  }
  const events = `<Period><EventStream schemeIdUri="urn:scte:scte35:2014:xml+bin" value="7"
    timescale="1000"><Event presentationTime="1500" duration="500" id="4294967295">
    <Signal xmlns="urn:scte:scte35:2013:xml"><Binary>/DA=</Binary></Signal></Event>
    <Event presentationTime="1500" id="4294967295"/></EventStream>`
  const dash = play(serve(film.replace('<Period>', events)))
  await until(() => dash.ended)
  const [event, ...more] = page.metadataBetween(0, 6)
  assert.deepEqual(more, [])
  assert.deepEqual([event.start, event.id, event.value], [1.5, 0xffffffff, '7'])

  const header = Buffer.concat([
    Buffer.from('000000207073736800000000edef8ba979d64acea3c827dcd51d21ed', 'hex'),
    Buffer.alloc(4),
  ])
  const name = (id, rest) => `#EXT-X-SESSION-DATA:DATA-ID="${id}",${rest}`
  const master = [
    '#EXTM3U',
    name('title', 'LANGUAGE="de",VALUE="Nacht"'),
    name('cast', 'URI="cast.json"'),
    name('poster', 'URI="poster.jpg",FORMAT=RAW'),
    '#EXT-X-SESSION-KEY:METHOD=SAMPLE-AES-CTR,KEYFORMAT="urn:uuid:x",' +
      `URI="data:text/plain;base64,${header.toString('base64')}"`,
    '#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="a",NAME="Deutsch",URI="a",' +
      'CHARACTERISTICS="public.machine-generated,public.translation"',
    '#EXT-X-STREAM-INF:BANDWIDTH=1000,CODECS="avc1.42E01E,mp4a.40.2",AUDIO="a"',
    'v',
  ].join('\n')
  const hls = play(serve(master), {})
  await until(() => hls.asked.length > 1)
  assert.deepEqual(page.sessionData, [
    { id: 'title', language: 'de', value: 'Nacht' },
    { id: 'cast', url: 'https://media.test/cast.json', format: 'json' },
    { id: 'poster', url: 'https://media.test/poster.jpg', format: 'raw' },
  ])
  assert.deepEqual(hls.licences, [header.toString('hex')])
  assert.ok(!hls.asked.includes('cast.json'))
})

test('a show can end a little later than its playlist says', (t) => {
  // Like a browser: no length below the last sound or picture.
  const buffers = []
  class Source extends Blob {
    length = Infinity
    get duration() {
      return this.length
    }
    set duration(seconds) {
      const late = buffers.some(({ buffered }) => buffered.length && buffered.end(0) > seconds)
      if (late) throw new DOMException('below the last timestamp', 'InvalidStateError')
      this.length = seconds
    }
    addSourceBuffer() {
      const buffer = Object.assign(new EventTarget(), { buffered: { length: 0 } })
      buffers.push(buffer)
      return buffer
    }
  }
  const usual = globalThis.MediaSource
  globalThis.MediaSource = Source
  const connection = new AbortController()
  t.after(() => {
    connection.abort()
    globalThis.MediaSource = usual
  })
  const video = Object.assign(new EventTarget(), { currentTime: 0 })
  const live = []
  const media = new MediaOutput(
    video,
    connection.signal,
    (is) => live.push(is),
    () => {},
  )
  media.duration(Infinity)
  media.prepare(0, 'video/mp4')
  media.prepare(1, 'audio/mp4')
  buffers[0].buffered = { length: 1, end: () => 32 }
  buffers[1].buffered = { length: 1, end: () => 32.021 }
  media.duration(32)
  assert.equal(media.source.duration, 32.021)
  assert.deepEqual(live, [true, false])
  // A longer one stays as it is.
  media.duration(60)
  assert.equal(media.source.duration, 60)
})

test('a request leaves nothing behind on the signal of its connection', async (t) => {
  // A live stream makes thousands of them every hour.
  const { host, seen, output } = simulate(t, serve(film))
  const before = getEventListeners(output.signal, 'abort').length
  host.play('https://media.test/film').catch(() => {})
  await until(() => seen.ended)
  assert.ok(seen.asked.length > 6)
  assert.equal(getEventListeners(output.signal, 'abort').length, before)

  globalThis.MediaSource ??= class extends Blob {}
  const connection = new AbortController()
  const { signal } = connection
  const media = new MediaOutput(
    Object.assign(new EventTarget(), { currentTime: 0 }),
    signal,
    () => {},
    () => {},
  )
  // A browser keeps a combined signal for as long as any of its sources.
  const combined = t.mock.method(AbortSignal, 'any').mock
  globalThis.location ??= { protocol: 'https:' }
  const answer = (url) => Object.defineProperty(new Response('here'), 'url', { value: url })
  const fetched = t.mock.method(globalThis, 'fetch', async (url) => answer(url)).mock
  const watch = { signal: new AbortController().signal, expect() {}, arrived() {} }
  const first = getEventListeners(signal, 'abort').length
  await media.mediaResource('https://media.test/v1', undefined, 1024, watch)
  assert.equal(getEventListeners(signal, 'abort').length, first)
  assert.ok(combined.calls.every((call) => !call.arguments[0].includes(signal)))

  // The end of the connection still ends a request.
  fetched.mockImplementation(async (_url, settings) => {
    await once(settings.signal, 'abort')
    throw settings.signal.reason
  })
  const pending = media.mediaResource('https://media.test/v2', undefined, 1024, watch)
  await pause(0)
  connection.abort(new Error('closed'))
  await assert.rejects(pending, /closed/)
})

test('a brief failure is tried again, and a lasting one keeps its status', async (t) => {
  let left = 1
  const brief = simulate(t, (path) => {
    if (path === 'v2' && left--) throw new MediaError('Busy.', 503)
    return serve(film)(path)
  })
  brief.host.play('https://media.test/film').catch(() => {})
  await until(() => brief.seen.ended)
  assert.equal(brief.seen.asked.filter((path) => path === 'v2').length, 2)

  const lasting = simulate(t, () => {
    throw new MediaError('No.', 403)
  })
  await assert.rejects(lasting.host.play('https://media.test/film'), (error) => {
    assert.deepEqual([error.code, error.status], ['http', 403])
    return true
  })
})

test('a page or half a segment instead of media is asked for again', async (t) => {
  for (const wrong of ['<!doctype html><title>Sign in</title>', named('v2').subarray(0, 9)]) {
    let left = 1
    const { host, seen } = simulate(t, (path) =>
      path === 'v2' && left-- ? wrong : serve(film)(path),
    )
    host.play('https://media.test/film').catch(() => {})
    await until(() => seen.ended)
    assert.equal(seen.asked.filter((path) => path === 'v2').length, 2)
    assert.equal(seen.appended.filter(([, name]) => name === 'v2').length, 1)
  }
})

test('a transport segment that cannot be read is no lost connection', async (t) => {
  const text = (...lines) => ['#EXTM3U', '#EXT-X-TARGETDURATION:4', ...lines].join('\n')
  const lists = {
    film: text(
      ...['low', 'high'].flatMap((name, i) => [
        `#EXT-X-STREAM-INF:BANDWIDTH=${1000 * (i + 1)},CODECS="avc1.42E01E,mp4a.40.2"`,
        name,
      ]),
    ),
    low: text('#EXTINF:4,', 'low1', '#EXT-X-ENDLIST'),
    high: text('#EXTINF:4,', 'high1', '#EXT-X-ENDLIST'),
  }
  const packet = Buffer.concat([Buffer.of(0x47), Buffer.alloc(187)])
  const { host, output, seen } = simulate(t, (path) => lists[path] ?? packet)
  output.remux = async () => {
    throw new Error('Invalid data found.')
  }
  // Another quality can have it. If not, the media is at fault.
  await assert.rejects(host.play('https://media.test/film'), { code: 'media' })
  const tries = (name) => seen.asked.filter((path) => path === name).length
  assert.deepEqual([tries('low1'), tries('high1')], [3, 3])
})

const movie = await readFile('testdata/Variable.mp4')
const moov = movie.indexOf('moov') - 4
const header = movie.subarray(moov, moov + movie.readUInt32BE(moov))
/** A recording in transport segments, of which some need FFmpeg while it is off. */
function transport(t, needs, count = 12) {
  const names = Array.from({ length: count }, (_, i) => 'part' + (i + 1))
  const list = ['#EXTM3U', '#EXT-X-TARGETDURATION:4']
  for (const name of names) list.push('#EXTINF:4,', name)
  const lists = {
    film: '#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1000,CODECS="avc1.42E01E,mp4a.40.2"\nlist',
    list: [...list, '#EXT-X-ENDLIST'].join('\n'),
  }
  const packet = (name) => Buffer.concat([Buffer.of(0x47), Buffer.from(name.padEnd(187))])
  const player = simulate(t, (path) => lists[path] ?? packet(path))
  player.output.remux = async (bytes) => {
    const name = Buffer.from(bytes).toString('latin1', 1).trim()
    const number = Number(name.slice(4))
    if (needs(number)) throw new NeedsFFmpeg('stream')
    const converted = Uint8Array.from(Buffer.concat([header, named(name)]))
    return { bytes: converted, origin: (number - 1) * 4 }
  }
  const over = player.host.play('https://media.test/film')
  over.catch(() => {})
  const parts = () => player.seen.asked.filter((path) => path.startsWith('part'))
  player.output.append = async (_track, _mime, bytes, shift) => {
    const name = nameOf(bytes.subarray(header.length))
    player.seen.appended.push([name, shift])
    // The viewer is always at the end of what there is, so nobody can wait long.
    player.video.currentTime = Number(name.slice(4)) * 4 - 0.1
    setTimeout(() => player.video.dispatchEvent(new Event('timeupdate')))
  }
  return { ...player, over, parts }
}
const turnedOff = { code: 'unsupported', message: /^This stream needs FFmpeg, which is turned off/ }

test('a stream that only FFmpeg reads ends at its second segment', async (t) => {
  const { over, parts } = transport(t, () => true)
  await assert.rejects(over, turnedOff)
  // A bad copy of the first one gets its chances.
  assert.deepEqual(parts(), ['part1', 'part1', 'part1', 'part2'])
  // The only segment there is does as well.
  await assert.rejects(transport(t, () => true, 1).over, turnedOff)
})

test('a stream goes on without one segment that only FFmpeg reads', async (t) => {
  for (const lacking of [1, 5]) {
    const { seen } = transport(t, (number) => number === lacking)
    await until(() => seen.ended)
    const got = new Set(seen.appended.map(([name]) => name))
    assert.equal(got.size, 11)
    assert.ok(!got.has('part' + lacking))
  }
})

test('a stream goes on without a segment that does not tell its time', async (t) => {
  const { output, seen } = transport(t, () => false)
  const { remux } = output
  output.remux = async (bytes) => {
    const { origin, ...made } = await remux(bytes)
    return origin === 16 ? made : { ...made, origin }
  }
  await until(() => seen.ended)
  const got = new Set(seen.appended.map(([name]) => name))
  assert.equal(got.size, 11)
  assert.ok(!got.has('part5'))
  assert.ok(seen.appended.every(([, shift]) => shift === 0))
})

test('a stream that needs FFmpeg later on ends with that reason', async (t) => {
  const { over, parts } = transport(t, (number) => number > 3)
  await assert.rejects(over, turnedOff)
  assert.ok(new Set(parts()).size > 5)
})

test('nothing happens after a connection closes', async (t) => {
  const { host, seen, stop } = simulate(t, serve(film))
  const over = host.play('https://media.test/film')
  await until(() => seen.asked.length > 1)
  stop.abort(new Error('closed'))
  await assert.rejects(over, /closed/)
  const { length } = seen.asked
  await pause(50)
  assert.equal(seen.asked.length, length)
})

test('a piece is timed without the wait before the next one', async () => {
  const clock = new PieceClock()
  // One byte at a time, as a slow connection can deliver it.
  for (const byte of piece) clock.accept(Uint8Array.of(byte))
  await pause(60)
  clock.accept(Buffer.concat([piece, piece]))
  assert.ok(clock.finish() < 40)
})

test('a live segment that ends inside a piece is incomplete', () => {
  for (const end of [3, 12, piece.length - 1]) {
    const clock = new PieceClock()
    clock.accept(piece)
    clock.accept(piece.subarray(0, end))
    assert.throws(() => clock.finish(), /incomplete/)
  }
  // Something else than pieces has no end to miss.
  const clock = new PieceClock()
  clock.accept(Buffer.from('\0\0\0\u0001abcd\0\0\0\0\0\0\0\u0001'))
  assert.ok(clock.finish() >= 1)
})

test('captions inside the picture are decoded once for every change', () => {
  const stop = new AbortController()
  const menu = new TextMenu(stop.signal)
  let freed = 0
  let taken = 0
  const captions = {
    snapshot: () => ({ number: ++taken, free: () => freed++ }),
  }
  const reader = new BroadcastReader(captions, menu)
  const first = reader.update(0)
  for (let i = 99; i >= 0; i--) assert.equal(reader.update(i / 20), first)
  menu.revision++
  assert.equal(reader.update(1).number, 2)
  assert.equal(freed, 1)
  stop.abort()
  assert.equal(reader.update(1), undefined)
  assert.equal(freed, 2)
})

test('a reconnect restores a late language by identity unless text was turned off', (t) => {
  globalThis.document = {
    createElement: () => ({ dataset: {}, style: { setProperty() {} }, setAttribute() {} }),
  }
  t.after(() => {
    delete globalThis.document
  })
  for (const [turnOff, service] of [[false], [true], [false, 'SERVICE2'], [true, 'SERVICE2']]) {
    const first = new AbortController()
    const second = new AbortController()
    let menu = new TextMenu(first.signal)
    const captions = new Captions(
      {},
      () => {},
      () => menu,
    )
    function publish(language, instreamId) {
      const { signal } = menu
      menu.tracks.push({
        index: menu.tracks.length,
        label: language,
        language,
        codec: instreamId ? 'cea708' : 'webvtt',
        instreamId,
        forced: false,
      })
      menu.plans.push({ open: () => ({ signal, error: '', update() {}, delay() {}, close() {} }) })
      menu.revision++
    }
    menu.ready = true
    publish('en', service)
    captions.select(0, 0)
    first.abort()
    menu = new TextMenu(second.signal)
    menu.ready = true
    if (service) publish('en', 'SERVICE1')
    else publish('fr')
    captions.update(1)
    assert.equal(captions.selected, null)
    if (turnOff) captions.select(null, 1)
    publish('en', service)
    captions.update(2)
    assert.equal(captions.selected, turnOff ? null : 1)
    second.abort()
  }
})
