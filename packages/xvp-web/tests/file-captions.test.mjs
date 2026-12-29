import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import test from 'node:test'
import init from '../generated/xvp.js'
import { FileServices } from '../src/file-captions.ts'

await init({ module_or_path: await readFile('packages/xvp-web/generated/xvp_bg.wasm') })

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
  const stop = media.services.listen(() => assert.fail('listener already removed'))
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
  let removed = 0
  media.services.listen(() => removed++)
  media.services.close()
  assert.equal(removed, 1)
  next.push(paint)
  next.advance(Infinity)
  assert.equal(changes, 2)
})

test('a gap resets an open screen without renumbering services', () => {
  const track = { index: 4, codec: 'subrip' }
  const media = { origin: 0, subtitles: [track] }
  const read = () => FileServices.watch(media, () => {})
  assert.equal(read(), undefined)
  media.video = { codec: 'vp9' }
  assert.equal(read(), undefined)
  media.video = { codec: 'mpeg2video' }
  const first = read()
  const paint = Buffer.from('000001b2474139340342fffc9429fcc8e9ff', 'hex')
  first.push({ timestamp: 1e6, data: paint })
  first.advance(1e6)
  assert.equal(media.subtitles[1].index, 5)
  const next = read()
  next.push({ timestamp: 3e6, data: Buffer.alloc(0) })
  next.advance(3e6)
  const cues = media.services.snapshot('CC1')
  cues.update(3)
  assert.equal(cues.count(), 0)
  cues.free()
  next.push({ timestamp: 4e6, data: paint })
  next.advance(4e6)
  // One DTVCC service 1 packet defining a visible window with Bonjour.
  const digital = Buffer.from(
    '000001b2474139340348ffff082efe9820fe0000fe0129fe0042fe6f6efe6a6ffe7572ff',
    'hex',
  )
  next.push({ timestamp: 5e6, data: digital })
  next.advance(Infinity)
  assert.equal(media.subtitles[2].instreamId, 'SERVICE1')
  assert.equal(media.subtitles[2].codec, 'cea708')
  assert.deepEqual(
    media.subtitles.map((t) => t.index),
    [4, 5, 6],
  )
  media.services.close()
})

test('long seeks scan unseen commands once and preserve presentation order', async () => {
  const media = { origin: 1, subtitles: [], video: { codec: 'mpeg2video' } }
  const paint = Buffer.from('000001b2474139340342fffc9429fcc8e9ff', 'hex')
  const erase = Buffer.from('000001b2474139340341fffc942cff', 'hex')
  const at = (seconds, data = Buffer.alloc(0), key = true) => ({
    data,
    timestamp: (seconds + media.origin) * 1e6,
    key,
  })
  const starts = []
  const read = (source) => {
    const { promise, resolve } = Promise.withResolvers()
    const reader = FileServices.watch(media, resolve, (from) => {
      starts.push(from)
      return ReadableStream.from(source)
    })
    return { ...reader, ready: promise }
  }
  const initial = read([])
  initial.push(at(0, paint))
  initial.advance(1e6)
  media.services.listen(() => {})
  const visible = (time) => {
    const cues = media.services.snapshot('CC1')
    cues.update(time)
    const text = cues.text(0)
    cues.free()
    return text
  }
  const ahead = read([
    at(0, paint),
    at(10),
    at(18, erase, false),
    at(17, paint, false),
    at(20),
    at(24),
    at(60),
  ])
  ahead.push(at(60))
  ahead.push(at(62, paint, false))
  ahead.advance(61e6)
  assert.equal(media.services.snapshot('CC1'), undefined)
  await ahead.ready
  assert.equal(visible(60), undefined)
  ahead.advance(63e6)
  assert.equal(visible(62), 'Hi')
  const warm = read([])
  warm.push(at(60))
  warm.advance(61e6)
  const back = read([at(0, paint), at(4), at(8)])
  back.push(at(8))
  back.advance(9e6)
  await back.ready
  assert.equal(visible(8), 'Hi')
  assert.deepEqual(starts, [1, 1])
  const skip = read([at(8, paint), at(35)])
  skip.push(at(35))
  skip.advance(36e6)
  await skip.ready
  assert.equal(visible(35), 'Hi')
  assert.deepEqual(starts, [1, 1, 9])
  const failed = read(
    (async function* () {
      yield at(36, erase)
      throw new Error('partial file')
    })(),
  )
  failed.push(at(50, paint))
  failed.advance(Infinity)
  await failed.ready
  assert.equal(visible(50), 'Hi')
  const old = read([at(50), at(59, erase)])
  old.push(at(60))
  const next = read([at(0, paint), at(31, erase, false), at(32)])
  next.push(at(30))
  next.advance(31e6)
  await next.ready
  assert.equal(visible(30), 'Hi')
  const aborted = read([Promise.reject(new Error('cancelled'))])
  aborted.push(at(65))
  const short = read([at(0, paint)])
  short.push(at(25))
  short.advance(26e6)
  await short.ready
  assert.equal(visible(25), undefined)
  media.services.close()
})

test('a silent seek while captions are off reads history only on first selection', async () => {
  const media = { origin: 0, subtitles: [], video: { codec: 'mpeg2video' } }
  const paint = {
    timestamp: 0,
    key: true,
    data: Buffer.from('000001b2474139340342fffc9429fcc8e9ff', 'hex'),
  }
  const held = { timestamp: 25e6, key: true, data: Buffer.alloc(0) }
  const erase = {
    timestamp: 28e6,
    key: true,
    data: Buffer.from('000001b2474139340341fffc942cff', 'hex'),
  }
  const first = FileServices.watch(media, () => {})
  first.push(paint)
  first.advance(0)
  let reads = 0
  const { promise, resolve } = Promise.withResolvers()
  const read = () =>
    FileServices.watch(media, resolve, () => {
      reads++
      return ReadableStream.from(
        reads === 1 ? [paint, held] : [paint, held, { ...held, timestamp: 55e6 }],
      )
    })
  const unused = read()
  unused.push(held)
  const current = read()
  current.push(held)
  current.push(erase)
  current.advance(held.timestamp)
  assert.equal(reads, 0)
  const stop = media.services.listen(() => {})
  const other = media.services.listen(() => {})
  assert.equal(reads, 1)
  await promise
  const visible = (seconds) => {
    const cues = media.services.snapshot('CC1')
    cues.update(seconds)
    const result = cues.text(0)
    cues.free()
    return result
  }
  assert.equal(visible(25), 'Hi')
  current.advance(erase.timestamp)
  assert.equal(visible(28), undefined)
  stop()
  other()
  const retry = read()
  retry.push({ ...held, timestamp: 55e6 })
  retry.advance(55e6)
  media.services.listen(() => {})()
  await new Promise(setImmediate)
  assert.equal(visible(55), undefined)
  const finish = media.services.listen(() => {})
  await new Promise(setImmediate)
  assert.equal(visible(55), 'Hi')
  assert.equal(reads, 3)
  finish()
  media.services.close()
})
