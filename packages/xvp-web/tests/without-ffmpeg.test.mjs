// Nothing of FFmpeg may start while an application has turned it off. The last
// tests plant a mistake into the source and expect the checks above to notice.
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { after, test } from 'node:test'
import { setTimeout as pause } from 'node:timers/promises'
import { createServer } from 'vite'

// What to replace in a module, by the number at the end of its address.
const planted = new Map()
const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, watch: null, hmr: false, ws: false },
  optimizeDeps: { noDiscovery: true },
  plugins: [
    {
      name: 'mistakes',
      enforce: 'pre',
      transform(code, id) {
        for (const [right, wrong] of planted.get(id.split('?plant=')[1]) ?? []) {
          assert.ok(code.includes(right), 'No longer in the source: ' + right)
          code = code.replace(right, wrong)
        }
        return code
      },
    },
  ],
})
after(() => server.close())
const load = (path) => server.ssrLoadModule('/packages/xvp-web/' + path)
const { default: init } = await load('generated/xvp.js')
const { default: initFiles } = await load('generated/files.js')
await init({ module_or_path: await readFile('packages/xvp-web/generated/xvp_bg.wasm') })
await initFiles({ module_or_path: await readFile('packages/xvp-web/generated/files_bg.wasm') })

const page = 'https://app.test/'
const assets = Object.fromEntries(
  ['engine', 'reader', 'decoder', 'extra', 'av2', 'own'].flatMap((name) => [
    [name, page + name + '.mjs'],
    [name + 'Wasm', page + name + '.wasm'],
  ]),
)
const reason = (what) => ({
  name: 'XvpError',
  code: 'unsupported',
  message: `This ${what} needs FFmpeg, which is turned off.`,
})

/** Workers and downloads that this page started. */
let workers = []
let downloads = []
globalThis.location = new URL(page)
// The page waits up to 90 seconds before it ends idle workers. The tests do not.
globalThis.window = { setTimeout: (...timer) => setTimeout(...timer).unref() }
globalThis.fetch = async (url) => {
  downloads.push(String(url))
  return new Response('', { status: 404 })
}
globalThis.Worker = class {
  sent = []
  constructor() {
    workers.push(this)
  }
  postMessage(message) {
    this.sent.push(message)
  }
  terminate() {
    this.ended = true
  }
}

function nothingStarted() {
  assert.deepEqual([workers.length, downloads], [0, []])
}
// A refusal comes at once, never as a time-out.
async function refused(what, job) {
  const late = pause(500).then(() => assert.fail('Still waiting for the ' + what))
  await assert.rejects(Promise.race([job(), late]), reason(what))
  nothingStarted()
}

const { signal } = new AbortController()
const file = (name = 'movie.flv') => new File(['media'], name)
const read = (stream) => stream.getReader().read()

/** Each way into the workers of FFmpeg, by the word for what needs it. */
const jobs = {
  probe: ['file', (codecs) => codecs.probeFile(file(), signal, 'reader')],
  registry: ['file', (codecs) => codecs.probeFile(file(), signal, 'decoder')],
  music: ['file', (codecs) => codecs.probeFile(file('song.mid'), signal, 'extra')],
  modern: ['file', (codecs) => codecs.probeFile(file('clip.ivf'), signal, 'av2')],
  pictures: ['file', (codecs) => read(codecs.packets(file(), 'video', 0, signal, false))],
  sound: ['file', (codecs) => read(codecs.packets(file(), 'audio', 0, signal, false))],
  stored: ['file', (codecs) => read(codecs.storedPackets(file(), 'audio', 0, signal, false))],
  text: [
    'subtitle track',
    (codecs) => codecs.textPackets(file(), signal, 0, 0, false, false).read(),
  ],
  bitmaps: [
    'subtitle track',
    (codecs) => codecs.textPackets(file(), signal, 0, 0, true, false).read(),
  ],
  pixels: ['file', (codecs) => codecs.pixelReader(file(), 0, signal).read()],
  decodedPictures: ['file', (codecs) => codecs.decoded(file(), 'video', 0, signal).read()],
  decodedSound: ['file', (codecs) => codecs.decoded(file(), 'audio', 0, signal).read()],
  broadcast: ['stream', (codecs) => codecs.broadcast('https://media.test/live.ts', signal).read()],
  fragmentSound: [
    'stream',
    (codecs) => new codecs.FragmentAudio(signal).decode(file(), 0, signal, () => {}),
  ],
}

/** What has to hold for the page's side of the workers. */
const checks = {
  async 'refuses every job at once'(codecs) {
    codecs.setFFmpeg(false)
    for (const [what, job] of Object.values(jobs)) await refused(what, () => job(codecs))
    // The same with workers that wait for the next seek.
    const release = codecs.holdCodecs()
    for (const [what, job] of Object.values(jobs)) await refused(what, () => job(codecs))
    release()
  },
  async 'never warms up'(codecs) {
    const release = codecs.holdCodecs()
    codecs.setFFmpeg(false)
    codecs.prepareCodecs(page + 'film.flv')
    codecs.prepareCodecs(file('song.mp3'))
    await pause(5)
    nothingStarted()
    release()
  },
  async 'ends the workers that wait'(codecs) {
    const release = codecs.holdCodecs()
    codecs.prepareCodecs(page + 'film.flv')
    await pause(5)
    assert.equal(workers.length, 2)
    assert.deepEqual(downloads, [assets.readerWasm])
    codecs.setFFmpeg(false)
    assert.ok(workers.every(({ ended }) => ended))
    // It can be on its way when the application decides.
    codecs.setFFmpeg(true)
    codecs.prepareCodecs(page + 'film.flv')
    codecs.setFFmpeg(false)
    workers = []
    downloads = []
    await pause(5)
    nothingStarted()
    release()
  },
  async 'does not open a moved reader again'(codecs) {
    const { VideoRetirement } = await load('src/shutdown.ts')
    const seeks = new VideoRetirement()
    const source = file()
    const old = new AbortController()
    const reading = read(codecs.packets(source, 'video', 0, old.signal, true))
    await pause(0)
    workers[0].onmessage({ data: { packets: [{ data: new Uint8Array(1), timestamp: 0 }] } })
    await reading
    seeks.replace((cause) => old.abort(cause))
    const moved = read(codecs.packets(source, 'video', 9, signal, true))
    moved.catch(() => {})
    await pause(0)
    assert.equal(workers.length, 1)
    const { id } = workers[0].sent.at(-1)
    codecs.setFFmpeg(false)
    workers[0].onmessage({ data: { sought: id, reopen: true } })
    const late = pause(500).then(() => assert.fail('Still waiting for the reader'))
    await assert.rejects(Promise.race([moved, late]), reason('file'))
    assert.equal(workers.length, 1)
    assert.ok(workers[0].sent.includes('shutdown') || workers[0].ended)
  },
  async 'tells the worker that converts segments'(codecs) {
    codecs.setFFmpeg(false)
    const converting = new codecs.Remuxer(signal).convert(file('part.ts'), signal)
    converting.catch(() => {})
    await pause(5)
    assert.deepEqual([workers.length, downloads], [1, []])
    assert.equal(workers[0].sent[0].ffmpeg, false)
    workers[0].onmessage({ data: { error: 'No.', needsFFmpeg: true } })
    await assert.rejects(converting, reason('stream'))
  },
  async 'stops an entry that forgot to ask'(codecs) {
    codecs.setFFmpeg(false)
    assert.throws(() => codecs.forgetful(), reason('file'))
    nothingStarted()
  },
}

let plants = 0
function change(path, ...replacements) {
  const id = String(++plants)
  planted.set(id, replacements)
  return load(`${path}?plant=${id}`)
}

// A way in that somebody adds later, straight to the workers that wait.
const last = '/** Hand on what a decoder returns while there is room for it. */'
const forgetful = [last, 'export const forgetful = () => take("decoder")\n' + last]
async function pageSide(...mistake) {
  const codecs = await change('src/codecs.ts', forgetful, ...mistake)
  workers = []
  downloads = []
  codecs.setCodecAssets(assets)
  return codecs
}
globalThis.EncodedVideoChunk = class {
  byteLength = 1
}

for (const [name, check] of Object.entries(checks))
  test('without FFmpeg the page ' + name, async () => check(await pageSide()))

test('stream audio only starts the decoder that keeps playing its fragments', async () => {
  const codecs = await pageSide()
  const release = codecs.holdCodecs()
  const stop = new AbortController()
  const decoding = new codecs.FragmentAudio(stop.signal).decode(file(), 0, stop.signal, () => {})
  try {
    await pause(20)
    assert.deepEqual(downloads, [assets.decoderWasm])
    assert.equal(workers.length, 1)
  } finally {
    stop.abort()
    await assert.rejects(decoding, { name: 'AbortError' })
    release()
  }
})

test('only true and false turn FFmpeg on and off', async () => {
  const codecs = await pageSide()
  for (const wrong of [undefined, null, 0, 'false'])
    assert.throws(() => codecs.setFFmpeg(wrong), TypeError)
  assert.equal(codecs.usesFFmpeg(), true)
})

// The worker runs in this process. Its loader counts what it starts.
const loader = `data:text/javascript,
  globalThis.started++;
  export default async () => ({ ccall: async () => (globalThis.started++, 0) })`
async function workerSide(...mistake) {
  const answers = []
  globalThis.started = 0
  globalThis.self = { postMessage: (message) => answers.push(message) }
  await change('src/codec-worker.ts', ...mistake)
  const { onmessage } = self
  return async (ffmpeg) => {
    const codecs = { ...assets, decoder: loader }
    const segment = new File(['No transport stream'], 'media')
    const job = {
      file: segment,
      track: 'fragment',
      software: true,
      start: 0,
      assets: codecs,
      ffmpeg,
    }
    onmessage({ data: job })
    await pause(20)
    return answers.splice(0)
  }
}
async function checkWorker(convert) {
  const [answer] = await convert(false)
  assert.equal(answer?.needsFFmpeg, true)
  assert.match(answer.error, /^This stream needs FFmpeg/)
  assert.equal(globalThis.started, 0)
  // It can hold the module from before.
  await convert(true)
  const { started } = globalThis
  assert.ok(started > 1)
  const [again] = await convert(false)
  assert.equal(again?.needsFFmpeg, true)
  assert.equal(globalThis.started, started)
}
test('a worker that converts segments leaves FFmpeg alone', async () =>
  checkWorker(await workerSide()))

// What a file turns out to be. The browser decodes the codecs that are named.
const fixture = async (name) => {
  const folder = 'testdata/'
  return new File([await readFile(folder + name)], name)
}
async function open(t, source, decodes, options) {
  workers = []
  downloads = []
  const codecs = await load('src/codecs.ts')
  const { inspect } = await load('src/media.ts')
  const support = ({ codec }) => ({ supported: decodes.some((name) => codec.startsWith(name)) })
  for (const name of ['VideoDecoder', 'AudioDecoder', 'VideoFrame'])
    globalThis[name] = window[name] = { isConfigSupported: async (config) => support(config) }
  codecs.setCodecAssets(assets)
  codecs.setFFmpeg(false)
  t.after(() => {
    codecs.setFFmpeg(true)
    for (const name of ['VideoDecoder', 'AudioDecoder', 'VideoFrame']) {
      delete globalThis[name]
      delete window[name]
    }
  })
  return inspect(source, signal, options)
}

test('a file plays without FFmpeg as far as the browser decodes it', async (t) => {
  const { nextDecoder } = await load('src/media.ts')
  const source = await fixture('Tracks.mkv')
  const whole = await open(t, source, ['avc1', 'mp4a'])
  assert.equal(whole.fullReader, false)
  assert.match(whole.videoDecoder.codec, /^avc1/)
  assert.match(whole.audioDecoder.codec, /^mp4a/)
  // A file without a picture lacks nothing. Turn the picture into another kind.
  const bytes = Buffer.from(await source.arrayBuffer())
  bytes[bytes.indexOf(Buffer.of(0x83, 0x81, 1)) + 2] = 0x20
  const music = await open(t, new File([bytes], 'music.mka'), ['mp4a'])
  assert.equal(music.video, undefined)
  assert.match(music.audioDecoder.codec, /^mp4a/)
  // There is nothing else to try for the picture. The sound can go missing.
  assert.equal(nextDecoder(whole, 'video'), undefined)
  assert.equal(nextDecoder(whole, 'audio').audioDecoder, undefined)
  // The track stays in the list, so a menu can say what the file has.
  const silent = await open(t, source, ['avc1'])
  assert.match(silent.videoDecoder.codec, /^avc1/)
  assert.equal(silent.audioDecoder, undefined)
  assert.deepEqual(
    silent.audioTracks.map(({ codec }) => codec),
    ['aac', 'aac'],
  )
  const [, other] = silent.audioTracks
  assert.equal(
    (await open(t, source, ['avc1'], { audioIndex: other.index })).audioDecoder,
    undefined,
  )
  nothingStarted()
})

test('a film plays without a sound that only FFmpeg knows', async (t) => {
  const { describeFile } = await load('src/file.ts')
  const codecs = await load('src/codecs.ts')
  const bytes = Buffer.from(await (await fixture('Tracks.mkv')).arrayBuffer())
  for (let at; (at = bytes.indexOf('A_AAC')) >= 0;) bytes.write('A_XXX', at)
  const source = new File([bytes], 'film.mkv')
  const media = await open(t, source, ['avc1', 'mp4a'])
  assert.match(media.videoDecoder.codec, /^avc1/)
  assert.equal(media.audioDecoder, undefined)
  assert.deepEqual(
    media.audioTracks.map(({ codec, label }) => [codec, label.includes('·')]),
    [
      ['', false],
      ['', false],
    ],
  )
  nothingStarted()
  // FFmpeg would play all of it, so it gets the same file as soon as it is allowed.
  codecs.setFFmpeg(true)
  assert.equal(await describeFile(source, signal), undefined)
  codecs.setFFmpeg(false)
  assert.equal((await describeFile(source, signal)).audioTracks.length, 2)
})

test('a file that needs FFmpeg says so', async (t) => {
  const source = await fixture('Tracks.mkv')
  for (const [input, decodes, options] of [
    [source, ['mp4a']],
    [source, ['avc1', 'mp4a'], { forceSoftware: true }],
    [file(), ['avc1', 'mp4a']],
    [file('song.mp3'), ['mp3']],
  ]) {
    await assert.rejects(open(t, input, decodes, options), reason('file'))
    nothingStarted()
  }
})

const skip = "job.track !== 'fragment'"
const mistakes = {
  'a job of any kind': ['  if (!ffmpeg && ' + skip + ') return refusal<T>(job)\n', ''],
  ...Object.fromEntries(
    ['probe', 'video', 'audio', 'text', 'live', 'fragment-audio'].map((track) => [
      'a job for ' + track,
      [skip, `${skip} && job.track !== '${track}'`],
    ]),
  ),
  'the name of a file': ['if (!ffmpeg || !pooled', 'if (!pooled'],
  'a module': ['  if (!ffmpeg) throw new NeedsFFmpeg()\n', ''],
  'the workers that wait': ['  if (!enabled) releaseCodecs()\n', ''],
  'a reader that moved': ['    if (!ffmpeg) {\n      shared', '    if (false) {\n      shared'],
  'a segment': ['job = { ...job, kind, ffmpeg }', 'job = { ...job, kind }'],
}
async function notice(mistake) {
  const noticed = []
  for (const [name, check] of Object.entries(checks))
    await check(await pageSide(mistake)).catch(() => noticed.push(name))
  return noticed
}
test('the checks accept a change that is no mistake', async () => {
  assert.deepEqual(await notice([skip, `(${skip})`]), [])
})
for (const [name, mistake] of Object.entries(mistakes))
  test('it is noticed when ' + name + ' forgets the setting', async () => {
    assert.notDeepEqual(await notice(mistake), [])
  })
test('it is noticed when the worker forgets the setting', async () => {
  const convert = await workerSide(["  if (!ffmpeg) throw new NeedsFFmpeg('stream')\n", ''])
  await assert.rejects(checkWorker(convert), assert.AssertionError)
})
