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
const { default: init } = await load('generated/xvp.js')
const { default: initFiles } = await load('generated/files.js')
const { describeFile, storedPackets } = await load('src/file.ts')
const { FileServices } = await load('src/file-captions.ts')
await server.close()
await init({ module_or_path: await readFile('packages/xvp-web/generated/xvp_bg.wasm') })
await initFiles({ module_or_path: await readFile('packages/xvp-web/generated/files_bg.wasm') })

test('a replaced packet reader cannot publish an unshown caption or erase', () => {
  const media = { video: { codec: 'mpeg2video' }, origin: 2, subtitles: [] }
  const erase = { timestamp: 2100000, data: Buffer.from('000001b2474139340341fffc942cff', 'hex') }
  const paint = {
    timestamp: 2033000,
    data: Buffer.from('000001b2474139340342fffc9429fcc8e9ff', 'hex'),
  }
  let changes = 0
  const read = () => FileServices.watch(media, () => changes++)
  const first = read()
  first.push(erase)
  first.push(paint)
  assert.deepEqual(media.subtitles, [])
  first.advance(paint.timestamp)
  assert.equal(media.subtitles[0].instreamId, 'CC1')
  const visible = (time) => {
    const cues = media.services.snapshot('CC1')
    cues.update(time)
    const text = cues.text(0)
    cues.free()
    return text
  }
  assert.equal(visible(0.04), 'Hi')
  assert.equal(media.services.lookback(10), 0)
  const stop = media.services.listen()
  assert.equal(media.services.lookback(10), 6)
  assert.equal(media.services.lookback(2), 2)
  assert.equal(media.services.lookback(paint.timestamp / 1e6 - media.origin), 0)
  stop()
  assert.equal(media.services.lookback(2), 0)
  const next = read()
  first.advance(Infinity)
  next.push(paint)
  next.advance(2200000)
  assert.equal(visible(0.2), 'Hi')
  next.push({ ...erase, timestamp: 2300000 })
  next.advance(Infinity)
  assert.equal(visible(0.31), undefined)
  assert.equal(changes, 2)
  assert.equal(media.subtitles.length, 1)
  media.services.close()
  next.push(paint)
  next.advance(Infinity)
  assert.equal(changes, 2)
})

/** An element of Matroska: a name in hexadecimal digits, and a number, a text or
 * other elements. */
function element(name, ...body) {
  const parts = body.map((part) => {
    if (typeof part !== 'number') return Buffer.from(part)
    const bytes = Buffer.alloc(4)
    bytes.writeUInt32BE(part)
    return bytes
  })
  const size = Buffer.alloc(4)
  const data = Buffer.concat(parts)
  size.writeUInt32BE(0x10000000 | data.length)
  return Buffer.concat([Buffer.from(name, 'hex'), size, data])
}

const rate = Buffer.alloc(8)
rate.writeDoubleBE(44100)
const sound = (number, ...more) =>
  element(
    'ae',
    element('d7', number),
    element('83', 2),
    ...more,
    element('86', 'A_AAC/MPEG4/LC'),
    element('e1', element('b5', rate), element('9f', 2)),
  )
const film = (tracks, blocks) =>
  new Blob([
    element('1a45dfa3', element('4282', 'matroska')),
    element(
      '18538067',
      element('1549a966', element('2ad7b1', 1_000_000)),
      element('1654ae6b', ...tracks),
      element('1f43b675', element('e7', 0), ...blocks),
    ),
  ])
const block = (track, time, data = [1, 2, 3]) =>
  element('a3', [0x80 | track, time >> 8, time & 255, 0x80, ...data])

test('the player learns how coarsely a file states its times', async () => {
  // A block of sound lasts 23.2 ms, and the file counts milliseconds. Without a
  // word about that every block would leave a gap or cut off the one before.
  const file = film([sound(1)], [block(1, 0), block(1, 23), block(1, 46), block(1, 70)])
  const { audio } = await describeFile(file, new AbortController().signal)
  assert.equal(audio.tickUs, 1000)
})

test('the sound that the author chose plays, and not the first one', async () => {
  const { signal } = new AbortController()
  const off = element('88', 0)
  const blocks = [block(1, 0, [1]), block(2, 0, [2]), block(3, 0, [3])]
  const heard = async (tracks) => {
    const file = film(tracks, blocks)
    const { preferred } = await describeFile(file, signal)
    const [packet] = await Array.fromAsync(storedPackets(file, 'audio', 0, signal, false))
    return [preferred?.audio, packet.data[0]]
  }
  assert.deepEqual(await heard([sound(1, off), sound(2), sound(3)]), [1, 2])
  // Nothing has to be said about the first one, and all can be off.
  assert.deepEqual(await heard([sound(1), sound(2, off), sound(3, off)]), [undefined, 1])
  assert.deepEqual(await heard([sound(1, off), sound(2, off), sound(3, off)]), [undefined, 1])
  // A choice is a choice.
  const file = film([sound(1, off), sound(2), sound(3)], blocks)
  assert.equal((await describeFile(file, signal, { audio: 2 })).preferred?.audio, 2)
})

test('a host may use one piece of memory for everything that it reads', async () => {
  // Two blocks of a file, so that the second read overwrites the first.
  const sounds = Array.from({ length: 400 }, (_, i) => new Uint8Array(1024).fill(i))
  const whole = film(
    [sound(1)],
    sounds.map((data, i) => block(1, i * 23, data)),
  )
  const bytes = new Uint8Array(await whole.arrayBuffer())
  const memory = new Uint8Array(256 * 1024)
  const file = {
    size: bytes.length,
    read(offset, count) {
      memory.set(bytes.subarray(offset, offset + count))
      return memory.subarray(0, count)
    },
  }
  const { signal } = new AbortController()
  await describeFile(file, signal)
  for (const time of ['first', 'second']) {
    const heard = await Array.fromAsync(
      storedPackets(file, 'audio', 0, signal, false),
      ({ data }) => data,
    )
    assert.equal(heard.length, sounds.length)
    const wrong = sounds.filter((data, i) => Buffer.compare(data, heard[i]))
    assert.equal(wrong.length, 0, `the ${time} time`)
  }
})

test('a film plays before its index is here, and a seek reads that', async () => {
  const seconds = Buffer.alloc(8)
  seconds.writeDoubleBE(40_000)
  const front = (index) => [
    element(
      '114d9b74',
      element('4dbb', element('53ab', [0x1c, 0x53, 0xbb, 0x6b]), element('53ac', index)),
    ),
    element('1549a966', element('2ad7b1', 1_000_000), element('4489', seconds)),
    element('1654ae6b', sound(1)),
  ]
  const clusters = Array.from({ length: 40 }, (_, second) =>
    element(
      '1f43b675',
      element('e7', second * 1000),
      block(1, 0, new Uint8Array(64 * 1024).fill(second)),
    ),
  )
  let at = Buffer.concat(front(0)).length
  const cues = clusters.map((cluster, second) => {
    const place = element('b7', element('f7', 1), element('f1', at))
    at += cluster.length
    return element('bb', element('b3', second * 1000), place)
  })
  const body = [...front(at), ...clusters, element('1c53bb6b', ...cues)]
  const head = element('1a45dfa3', element('4282', 'matroska'))
  const bytes = new Uint8Array(await new Blob([head, element('18538067', ...body)]).arrayBuffer())
  const reads = []
  const file = {
    size: bytes.length,
    read(offset, count) {
      reads.push(offset)
      return bytes.slice(offset, offset + count)
    },
  }
  const { signal } = new AbortController()
  const { duration } = await describeFile(file, signal)
  const first = async (start) => {
    for await (const { data } of storedPackets(file, 'audio', start, signal, false)) return data[0]
  }
  assert.equal(duration, 40)
  assert.equal(await first(0), 0)
  assert.ok(Math.max(...reads) < 1024 * 1024, reads.join())
  assert.equal(await first(30.01), 30)
  assert.ok(Math.max(...reads) >= bytes.length - 256 * 1024, reads.join())
})
