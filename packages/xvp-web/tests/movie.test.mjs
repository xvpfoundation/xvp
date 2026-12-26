import test from 'node:test'
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import init, { MovieProbe, RawTimeline } from '../generated/xvp.js'

await init({ module_or_path: await readFile('packages/xvp-web/generated/xvp_bg.wasm') })
const fixture = await readFile('testdata/Variable.mp4')
const start = fixture.indexOf('moov') - 4
const moov = fixture.subarray(start, start + fixture.readUInt32BE(start))

function verify(size, ranges, estimate = 0.64) {
  const movie = new MovieProbe(size)
  try {
    for (const [offset, bytes] of ranges) movie.observe(offset, bytes)
    return movie.end(estimate)
  } finally {
    movie.free()
  }
}

test('probe handles split headers, partial overlaps and sparse media above 4 GiB', () => {
  for (const stride of [1, 7, 32, 257, 4096]) {
    const ranges = []
    for (let cursor = 0; cursor < fixture.length; cursor += stride) {
      ranges.push([cursor, fixture.subarray(cursor, cursor + stride + 1)])
    }
    assert.equal(verify(fixture.length, ranges), 0.96)
  }
  const header = Buffer.alloc(16)
  header.writeUInt32BE(1)
  header.write('mdat', 4)
  const offset = 2 ** 32 + 123
  header.writeBigUInt64BE(BigInt(offset), 8)
  const large = [
    [0, header.subarray(0, 9)],
    [9, header.subarray(9)],
    [offset, moov],
  ]
  assert.equal(verify(offset + moov.length, large), 0.96)
})

test('incomplete or conflicting top-level boxes cannot override demuxer timing', () => {
  assert.equal(verify(fixture.length, [[0, fixture.subarray(0, start)]]), undefined)
  assert.equal(verify(fixture.length, [[0, fixture]], 0.82), undefined)
  for (const bytes of [
    Buffer.concat([fixture, moov]),
    Buffer.concat([fixture, Buffer.from('000000086d6f6f66', 'hex')]),
    Buffer.concat([fixture, Buffer.from('000000016d646174ffffffffffffffff', 'hex')]),
    fixture.subarray(0, fixture.length - 1),
  ])
    assert.equal(verify(bytes.length, [[0, bytes]]), undefined)
  const hidden = Buffer.alloc(8 + moov.length)
  hidden.writeUInt32BE(hidden.length)
  hidden.write('mdat', 4)
  moov.copy(hidden, 8)
  assert.equal(verify(hidden.length, [[0, hidden]]), undefined)
})

test('raw stream duration requires a bounded scan and whole ticks across the WASM boundary', () => {
  for (const size of [0, -1, 0.1, NaN, Infinity, 16 * 1024 * 1024 + 1])
    assert.equal(RawTimeline.create('h264', size), undefined)
  assert.equal(RawTimeline.create('mov', 4096), undefined)
  const raw = RawTimeline.create('hevc', 16 * 1024 * 1024)
  try {
    assert.equal(raw.finish(144, 7200000, 1, 1200000), 6)
    assert.equal(raw.finish(RawTimeline.max_packets() + 1, 144000, 1, 90000), undefined)
    for (const ticks of [0, -1, NaN, 0.1, 143, Infinity, 900 * 90000 + 1])
      assert.equal(raw.finish(144, ticks, 1, 90000), undefined)
  } finally {
    raw.free()
  }
})
