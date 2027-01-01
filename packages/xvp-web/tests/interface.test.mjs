// The parts of the finished player that need no page. element.spec.mjs tests the rest.
import assert from 'node:assert/strict'
import test from 'node:test'
import { createServer } from 'vite'

const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, watch: null, hmr: false, ws: false },
  optimizeDeps: { noDiscovery: true },
})
const load = (name) => server.ssrLoadModule(`/packages/xvp-web/src/ui/${name}.ts`)
const { bufferTrack, timeRanges } = await load('buffer')
const { clock } = await load('clock')
const { Edge } = await load('edge')
const { readChapters, readCues } = await load('cues')
const { press } = await load('keys')
const { Level } = await load('level')
const { Pictures } = await load('pictures')
const { fitting, heights, nameOf } = await load('media')
const { languageName, noted, shortNames } = await load('subtitles')
const { Words } = await load('words')
const { translated } = await load('../labels')
await server.close()

test('a missing thumbnail sheet stops retrying and the next title starts clean', async (t) => {
  const wait = () => new Promise((resolve) => setImmediate(resolve))
  const shown = []
  const pictures = new Pictures({}, (picture) => shown.push(picture))
  const url = 'https://example.test/board.vtt'
  const board = 'WEBVTT\n\n00:00.000 --> 00:10.000\nsheet.jpg#xywh=0,0,160,90\n'
  t.mock.method(globalThis, 'fetch', async () => new Response(board))
  let attempts = 0
  globalThis.Image = class {
    naturalWidth = 160
    naturalHeight = 90
    async decode() {
      if (++attempts <= 10) throw Error('missing sheet')
    }
  }
  t.after(() => delete globalThis.Image)
  pictures.reset(url)
  await wait()
  pictures.at(1)
  await wait()
  assert.equal(attempts, 1)
  assert.deepEqual(shown, [])
  assert.equal(pictures.none, true)
  attempts = 10
  pictures.reset(url)
  await wait()
  pictures.at(1)
  await wait()
  assert.equal(shown.length, 1)
  assert.equal(pictures.at(2), shown[0])
})

test('a thumbnail at the edge of its sheet keeps the part that is there', async (t) => {
  const wait = () => new Promise((resolve) => setImmediate(resolve))
  const shown = []
  const pictures = new Pictures({}, (picture) => shown.push(picture))
  const board =
    'WEBVTT\n\n00:00.000 --> 00:10.000\nsheet.jpg#xywh=0,0,160,90\n\n' +
    '00:10.000 --> 00:20.000\nsheet.jpg#xywh=160,0,160,90\n'
  t.mock.method(globalThis, 'fetch', async () => new Response(board))
  globalThis.Image = class {
    naturalWidth = 318
    naturalHeight = 90
    async decode() {}
  }
  t.after(() => delete globalThis.Image)
  pictures.reset('https://example.test/board.vtt')
  await wait()
  pictures.at(12)
  await wait()
  const { x, y, width, height } = shown[0]
  assert.deepEqual([x, y, width, height], [160, 0, 158, 90])
  pictures.at(1)
  await wait()
  assert.equal(shown[1].width, 160)
})

test('silence returns to the last level that could be heard', () => {
  const level = new Level(0.55)
  level.mute()
  assert.equal(level.value, 0)
  assert.equal(level.heard, 0.55)
  level.mute()
  assert.equal(level.value, 0.55)
  level.set(0)
  level.mute()
  assert.equal(level.value, 0.55)
  assert.equal(new Level(0.3, true).value, 0)
})

test('a page can set the level and the silence apart, as on a video element', () => {
  const level = new Level(1)
  level.follow(0.4, true)
  assert.ok(level.muted)
  assert.equal(level.heard, 0.4)
  level.follow(0.4, false)
  assert.equal(level.value, 0.4)
  level.follow(0, false)
  assert.ok(level.muted)
  assert.equal(level.heard, 0.4)
})

test('a level above zero is heard again, unless the page has muted the player', () => {
  const level = new Level(0.8)
  level.change(0)
  assert.ok(level.muted)
  // The player reports the last level and that it is muted.
  level.follow(0.8, true)
  level.change(0.5)
  assert.equal(level.value, 0.5)

  level.silence(true)
  level.change(0)
  level.change(0.4)
  assert.equal(level.value, 0)
  level.silence(false)
  assert.equal(level.value, 0.4)

  level.change(0)
  level.silence(true)
  level.change(0.6)
  assert.ok(level.muted)
  assert.equal(level.heard, 0.6)
})

test('steps of the volume reach both ends exactly', () => {
  const level = new Level(0.07)
  for (let i = 0; i < 2; i++) level.set(level.value - 0.05)
  assert.equal(level.value, 0)
  for (let i = 0; i < 25; i++) level.set(level.value + 0.05)
  assert.equal(level.value, 1)
  level.set(NaN)
  assert.equal(level.value, 1)
})

test('elapsed time shows hours only when there are any', () => {
  assert.equal(clock(0), '0:00')
  assert.equal(clock(65.9), '1:05')
  assert.equal(clock(59.999), '1:00')
  assert.equal(clock(3723), '1:02:03')
  assert.equal(clock(90061), '25:01:01')
  assert.equal(clock(-1), '0:00')
  assert.equal(clock(Infinity), '0:00')
})

test('the buffered rail clips live ranges while preserving unloaded gaps', () => {
  const ranges = [
    { start: 5, end: 15 },
    { start: 18, end: 19 },
    { start: 25, end: 42 },
    { start: 48, end: 49 },
  ]
  assert.equal(
    bufferTrack(ranges, 10, 30),
    'linear-gradient(to right, transparent 0%, var(--buffer-color) 0% 25%, transparent 25%, ' +
      'transparent 40%, var(--buffer-color) 40% 45%, transparent 45%, ' +
      'transparent 75%, var(--buffer-color) 75% 100%, transparent 100%)',
  )
  assert.equal(bufferTrack(ranges, 10, Infinity), 'none')
  assert.equal(bufferTrack(ranges, 10, 10), 'none')
  assert.equal(bufferTrack([], 0, 100), 'none')
  assert.equal(bufferTrack(ranges, 20, 25), 'none')
})

test('ranges answer as those of a video element', () => {
  const ranges = timeRanges([
    { start: 1, end: 2 },
    { start: 5, end: 9 },
  ])
  assert.deepEqual([ranges.length, ranges.start(1), ranges.end(1)], [2, 5, 9])
  assert.throws(() => ranges.start(2), { name: 'IndexSizeError' })
  assert.throws(() => timeRanges([]).end(0), { name: 'IndexSizeError' })
})

test('chapter files may have names, settings, comments and Windows line ends', () => {
  const file = [
    'WEBVTT - chapters',
    '',
    'NOTE two chapters',
    '',
    'intro',
    '00:00.000 --> 00:12.500 align:start',
    'Beginning',
    '',
    '01:00:00.000 --> 01:00:01.000',
    'One hour',
    'later',
    '',
    '00:13.000 --> 00:14.000',
    '',
  ].join('\r\n')
  assert.deepEqual(readCues(file), [
    { start: 0, end: 12.5, text: 'Beginning' },
    { start: 3600, end: 3601, text: 'One hour\nlater' },
  ])
  assert.deepEqual(readCues('not a file of cues'), [])
})

test('chapter names lose their tags and escapes, and addresses of pictures keep theirs', () => {
  const file = (...lines) =>
    'WEBVTT\n\n' + lines.map((line) => `00:00.000 --> 00:20.000\n${line}\n\n`).join('')
  const names = (...lines) => readChapters(file(...lines)).map(({ title }) => title)
  assert.deepEqual(names('Tom &amp; Jerry', '<c.loud>The <i>Sea</i></c>'), [
    'Tom & Jerry',
    'The Sea',
  ])
  assert.deepEqual(names('&lt;3&gt;', 'a&nbsp;b', '&lrm;a&rlm;', '&quot;It&apos;s&quot;'), [
    '<3>',
    'a\u00a0b',
    '\u200ea\u200f',
    `"It's"`,
  ])
  const plain = ['AT&T', '1 < 2', '1 < 2 > 0', '<3', '&copy']
  assert.deepEqual(names(...plain), plain)
  // Nothing is read twice, and a name can be empty without its tags.
  assert.deepEqual(names('&amp;lt;', '&lt;i&gt;', '<00:01.000>Now', '<i></i>'), [
    '&lt;',
    '<i>',
    'Now',
  ])
  // A broken file must not hold up the page.
  const broken = '<c'.repeat(40_000)
  const began = performance.now()
  assert.deepEqual(names(broken), [broken])
  assert.ok(performance.now() - began < 1000)
  const address = 'sheet.jpg?a=1&lt;=2&amp;b=<i>#xywh=0,0,160,90'
  assert.equal(readCues(file(address))[0].text, address)
})

test('the size follows the player, and what the browser knows of the connection', () => {
  const sizes = [1080, 720, 480, 360]
  assert.equal(fitting(sizes, 180), 360)
  // A picture that is a little small still looks sharp.
  assert.equal(fitting(sizes, 400), 360)
  assert.equal(fitting(sizes, 401), 480)
  assert.equal(fitting(sizes, 800), 720)
  assert.equal(fitting(sizes, 2160), 1080)
  assert.equal(fitting(sizes, 2160, { effectiveType: '4g' }), 1080)
  assert.equal(fitting(sizes, 2160, { effectiveType: '3g' }), 480)
  assert.equal(fitting(sizes, 2160, { effectiveType: '2g' }), 360)
  assert.equal(fitting(sizes, 2160, { effectiveType: '4g', saveData: true }), 360)
})

test('a title has sizes only if each of several files has one', () => {
  const file = (height) => ({ source: `${height}.mp4`, height })
  assert.deepEqual(heights({ source: [file(360), file(1080), file(720)] }), [1080, 720, 360])
  assert.deepEqual(heights({ source: [file(360), { source: 'other.webm' }] }), [])
  assert.deepEqual(heights({ source: [file(360)] }), [])
  assert.deepEqual(heights({ source: 'video.mp4' }), [])
})

test('files and tracks have names that people know', () => {
  const file = (name) => ({ source: new File([], name) })
  assert.equal(nameOf(file('Summer 2024.final.mov')), 'Summer 2024.final')
  assert.equal(nameOf(file('.mp4')), '.mp4')
  assert.equal(nameOf({ ...file('a.mp4'), title: 'Summer' }), 'Summer')
  assert.equal(nameOf({ source: '/a.mp4' }), '')
  assert.equal(languageName('de'), 'Deutsch')
  assert.equal(languageName('und'), '')
  assert.equal(languageName('no such tag'), '')
  // The format shows only where nothing else tells two tracks apart.
  assert.deepEqual(shortNames(['English · AAC', 'English · AC-3', 'Deutsch · AAC']), [
    'English · AAC',
    'English · AC-3',
    'Deutsch',
  ])
  assert.deepEqual(shortNames(['English · AAC', 'English · AAC']), [
    'English · AAC (1)',
    'English · AAC (2)',
  ])
})

test('a track is named with what is special about it, unless its name says so', () => {
  const words = new Words('ar')
  assert.equal(noted('الإنجليزية', {}, words), 'الإنجليزية')
  const all = { description: true, machineGenerated: true, translation: true }
  assert.equal(noted('الإنجليزية', all, words), 'الإنجليزية (الوصف الصوتي، مولّد تلقائيًا، ترجمة)')
  assert.equal(noted('الإنجليزية، ترجمة', { translation: true }, words), 'الإنجليزية، ترجمة')
  assert.equal(
    noted('English', all, new Words('fr')),
    'English (Audio description, Auto-generated, Translation)',
  )
})

test('a word that is undefined is as if it was never there', () => {
  const missing = new Words('ar', { retry: undefined, play: undefined, language: undefined })
  const plain = new Words('ar')
  assert.equal(missing.say('retry'), plain.say('retry'))
  assert.deepEqual({ ...missing.transport }, { ...plain.transport })
  assert.equal(translated('ar', { play: undefined }).play, translated('ar', {}).play)
  const given = new Words('ar', { retry: 'إعادة', play: 'ابدأ' })
  assert.equal(given.say('retry'), 'إعادة')
  assert.equal(given.transport.play, 'ابدأ')
  for (const wrong of [{ play: ' ' }, { play: null }, { position: 'x' }, { nothing: 'x' }]) {
    assert.throws(() => new Words('ar', wrong), TypeError)
    assert.throws(() => translated('ar', wrong), TypeError)
  }
})

/** Watch a live stream for some time. It arrives in steps of six seconds and keeps `past` seconds.
 * The viewer plays 18 seconds or more behind its end. */
function broadcast(past, { edge = new Edge(), event = false } = {}) {
  const stream = { edge, time: 1000, position: 982, seen: [] }
  const window = (time) => {
    const end = Math.floor(time / 6) * 6
    return { start: event ? 0 : end - past, end }
  }
  stream.run = (seconds, { playing = true, fresh = true, encoder = true } = {}) => {
    for (let i = 0; i < seconds * 4; i++) {
      stream.time += 0.25
      if (!encoder) stream.lag = (stream.lag ?? 0) + 0.25
      if (fresh) stream.window = window(stream.time - (stream.lag ?? 0))
      if (playing) stream.position = Math.min(stream.position + 0.25, stream.window.end)
      const now = stream.time * 1000
      edge.note(stream.position, stream.window, now)
      const late = edge.late(stream.position, now)
      stream.seen.push({ late, ...edge.range(now) })
    }
    return stream.seen.splice(0)
  }
  return stream
}

test('a live stream stays live although it arrives in steps', () => {
  const stream = broadcast(120)
  const seen = stream.run(60)
  assert.ok(seen.every(({ late }) => !late))
  // The timeline moves on evenly. Its end is where the viewer is.
  const steps = seen.slice(1).map(({ start, end }, i) => [start - seen[i].start, end - seen[i].end])
  assert.ok(steps.slice(48).every(([start, end]) => start === 0.25 && end === 0.25))
  assert.equal(seen.at(-1).end, stream.position)
})

test('a pause makes a viewer late by just that time', () => {
  const stream = broadcast(120)
  stream.run(30)
  const seen = stream.run(20, { playing: false })
  assert.equal(
    seen.findIndex(({ late }) => late),
    16,
  )
  const after = stream.run(30)
  assert.ok(after.every(({ late }) => late))
  assert.ok(
    after.every(({ end }, i) => Math.abs(end - (stream.position - 30 + (i + 1) / 4) - 20) < 0.01),
  )
})

test('a lost network makes a viewer late, a stopped camera does not', () => {
  const lost = broadcast(120)
  lost.run(30)
  // It plays what it has. Then it waits.
  lost.run(60, { fresh: false })
  assert.ok(
    lost
      .run(12)
      .slice(24)
      .every(({ late }) => late),
  )

  const stopped = broadcast(120)
  stopped.run(30)
  assert.ok(stopped.run(60, { encoder: false }).every(({ late }) => !late))
  assert.ok(stopped.run(30).every(({ late }) => !late))
})

test('five seconds back stay five seconds when the next step comes a little late', () => {
  const stream = broadcast(120)
  stream.run(31)
  stream.position -= 5
  stream.lag = 0.5
  const seen = stream.run(12)
  assert.ok(
    seen.every(({ end, late }, i) => late && end - (stream.position - 12 + (i + 1) / 4) === 5),
  )
})

test('only a stream with enough of its past has a timeline', () => {
  assert.ok(
    broadcast(30)
      .run(30)
      .every(({ end }) => end === undefined),
  )
  assert.ok(
    broadcast(60)
      .run(30)
      .every(({ end }) => end > 0),
  )
  // An event keeps everything since its start.
  const event = broadcast(0, { event: true }).run(30)
  assert.ok(event.every(({ start }) => start === 0))
  // A camera without a window is always live.
  const camera = new Edge()
  camera.note(5, undefined, 0)
  assert.equal(camera.late(5, 60000), false)
  assert.equal(camera.range(60000), undefined)
})

/** What the player does for a key of a layout, such as `mute`, or `jump 1`. */
function pressed(code, key, shiftKey = false) {
  const done = []
  const get = (_, name) => (value) => done.push(value === undefined ? name : `${name} ${value}`)
  const event = { code, key, shiftKey, composedPath: () => [], preventDefault() {} }
  press(event, new Proxy({}, { get }))
  return done.join()
}

test('a key that types a Latin letter or a sign does what it types', () => {
  // AZERTY
  assert.equal(pressed('KeyM', '?', true), 'shortcuts')
  assert.equal(pressed('KeyM', ','), 'frame -1')
  assert.equal(pressed('Semicolon', 'm'), 'mute')
  assert.equal(pressed('Semicolon', 'M', true), 'mute')
  // Dvorak
  assert.equal(pressed('KeyI', 'c'), 'captions')
  assert.equal(pressed('KeyV', 'k'), 'toggle')
  assert.equal(pressed('KeyV', 'K', true), 'toggle')
  assert.equal(pressed('KeyK', 't'), '')
  // Bépo
  assert.equal(pressed('KeyF', 'e'), '')
  assert.equal(pressed('KeyN', "'"), '')
})

test('a key that types another script goes by its place', () => {
  // Russian
  assert.equal(pressed('KeyK', 'л'), 'toggle')
  assert.equal(pressed('KeyC', 'С', true), 'captions')
  // Arabic, where one key types two letters
  assert.equal(pressed('KeyM', 'ة'), 'mute')
  assert.equal(pressed('KeyF', 'ب'), 'fullscreen')
  assert.equal(pressed('KeyB', 'لا'), '')
  // While an input method writes
  assert.equal(pressed('KeyC', 'Process'), 'captions')
})

test('the digits jump by their place in every layout', () => {
  assert.equal(pressed('Digit1', '&'), 'jump 1')
  assert.equal(pressed('Digit2', 'é'), 'jump 2')
  assert.equal(pressed('Digit1', '1', true), 'jump 1')
  assert.equal(pressed('Digit3', '٣'), 'jump 3')
  assert.equal(pressed('Numpad5', '5'), 'jump 5')
  assert.equal(pressed('Digit1', '!', true), '')
})
