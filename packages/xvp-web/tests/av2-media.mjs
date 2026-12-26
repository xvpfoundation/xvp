// AV2 test media. No released muxer writes AV2 yet, so wrap the packets of a
// clip from the reference encoder. It is two seconds of 176x144 at 25 fps in
// 28 packets, several of which show two pictures.
import { readFileSync } from 'node:fs'
import { deflateSync } from 'node:zlib'

export const ivf = () => readFileSync(new URL('./media/av2.ivf', import.meta.url))
const pictures = 50

function parse(file) {
  const packets = []
  for (let at = 32; at + 12 <= file.length;) {
    const size = file.readUInt32LE(at)
    const data = file.subarray(at + 12, at + 12 + size)
    // A packet that decoding can start from has a sequence header (type 1)
    // after the two-byte temporal delimiter and a size of up to two bytes.
    const key = data[data[2] & 0x80 ? 4 : 3] >> 2 === 1
    packets.push({ time: Number(file.readBigUInt64LE(at + 4)), data, key })
    at += 12 + size
  }
  return {
    width: file.readUInt16LE(12),
    height: file.readUInt16LE(14),
    rate: file.readUInt32LE(16),
    packets: packets.map((p, i) => ({ ...p, span: (packets[i + 1]?.time ?? pictures) - p.time })),
  }
}

const u16 = (...values) => Buffer.concat(values.map((v) => Buffer.from([v >> 8, v & 255])))
const u32 = (...values) => {
  const out = Buffer.alloc(4 * values.length)
  values.forEach((v, i) => out.writeUInt32BE(v >>> 0, 4 * i))
  return out
}

export function mp4() {
  const { width, height, rate, packets } = parse(ivf())
  const box = (type, ...parts) => {
    const body = Buffer.concat(parts)
    return Buffer.concat([u32(body.length + 8), Buffer.from(type), body])
  }
  const matrix = u32(0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x40000000)
  const entry = box(
    'av02',
    Buffer.alloc(6),
    u16(1),
    Buffer.alloc(16),
    u16(width, height),
    u32(0x480000, 0x480000, 0),
    u16(1),
    Buffer.alloc(32),
    u16(24, 0xffff),
  )
  const media = Buffer.concat(packets.map((p) => p.data))
  const keys = packets.flatMap((p, i) => (p.key ? [i + 1] : []))
  const type = box('ftyp', Buffer.from('isom'), u32(0), Buffer.from('isommp42'))
  const movie = (offset) =>
    box(
      'moov',
      box(
        'mvhd',
        u32(0, 0, 0, rate, pictures, 0x10000),
        u16(0x100, 0),
        u32(0, 0),
        matrix,
        u32(0, 0, 0, 0, 0, 0, 2),
      ),
      box(
        'trak',
        box(
          'tkhd',
          u32(3, 0, 0, 1, 0, pictures, 0, 0),
          u16(0, 0, 0, 0),
          matrix,
          u32(width << 16, height << 16),
        ),
        box(
          'mdia',
          box('mdhd', u32(0, 0, 0, rate, pictures), u16(0x55c4, 0)),
          box('hdlr', u32(0, 0), Buffer.from('vide'), u32(0, 0, 0), Buffer.from('\0')),
          box(
            'minf',
            box('vmhd', u32(1), u16(0, 0, 0, 0)),
            box('dinf', box('dref', u32(0, 1), box('url ', u32(1)))),
            box(
              'stbl',
              box('stsd', u32(0, 1), entry),
              box('stts', u32(0, packets.length), ...packets.map((p) => u32(1, p.span))),
              box('stss', u32(0, keys.length, ...keys)),
              box('stsc', u32(0, 1, 1, packets.length, 1)),
              box('stsz', u32(0, 0, packets.length, ...packets.map((p) => p.data.length))),
              box('stco', u32(0, 1, offset)),
            ),
          ),
        ),
      ),
    )
  const start = type.length + movie(0).length + 8
  return Buffer.concat([type, movie(start), box('mdat', media)])
}

export const matroska = () => wrapMatroska('V_AV2', parse(ivf()))

// One video track in one cluster. A compressed track stores each packet as a
// zlib stream, as MKVToolNix does for some codecs.
export function wrapMatroska(codec, { width, height, rate, packets }, compressed = false) {
  const last = packets.at(-1)
  const element = (id, ...parts) => {
    const body = Buffer.concat(parts)
    return Buffer.concat([
      Buffer.from(id, 'hex'),
      Buffer.from([0x10 | (body.length >>> 24)]),
      u32(body.length).subarray(1),
      body,
    ])
  }
  const number = (value) => u32(value)
  const float = (value) => {
    const out = Buffer.alloc(8)
    out.writeDoubleBE(value)
    return out
  }
  const ms = (time) => Math.round((time * 1000) / rate)
  return Buffer.concat([
    element(
      '1a45dfa3',
      element('4282', Buffer.from('matroska')),
      element('4287', number(4)),
      element('4285', number(2)),
    ),
    element(
      '18538067',
      element(
        '1549a966',
        element('2ad7b1', number(1_000_000)),
        element('4489', float(ms(last.time + last.span))),
      ),
      element(
        '1654ae6b',
        element(
          'ae',
          element('d7', number(1)),
          element('73c5', number(1)),
          element('83', Buffer.from([1])),
          element('86', Buffer.from(codec)),
          element('e0', element('b0', number(width)), element('ba', number(height))),
          ...(compressed
            ? [element('6d80', element('6240', element('5034', element('4254', Buffer.from([0])))))]
            : []),
        ),
      ),
      element(
        '1f43b675',
        element('e7', number(0)),
        ...packets.map((p) =>
          element(
            'a3',
            Buffer.from([0x81]),
            u16(ms(p.time)),
            Buffer.from([p.key ? 0x80 : 0]),
            compressed ? deflateSync(p.data) : p.data,
          ),
        ),
      ),
    ),
  ])
}
