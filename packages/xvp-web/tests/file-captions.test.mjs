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
