import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'

function parity(byte) {
  let high = 0x80
  for (let bits = byte; bits; bits &= bits - 1) high ^= 0x80
  return byte | high
}

// 30 fps. A single field-1 pair per frame, with each control repeated.
// CC1 loads "Hello" offscreen, flips at 0.5 s, and erases at 3 s. Leave
// "Roll" on screen so the discontinuity at 4 s must explicitly reset it.
const cc1 = new Map()
function pairs(start, ...words) {
  words.forEach((word, i) => cc1.set(start + i, [0xfc, parity(word >> 8), parity(word & 0x7f)]))
}
pairs(6, 0x1420, 0x1420, 0x142e, 0x142e, 0x1470, 0x1470, 0x4865, 0x6c6c, 0x6f00, 0x142f, 0x142f)
pairs(90, 0x142c, 0x142c)
pairs(102, 0x1425, 0x1425, 0x1470, 0x1470, 0x526f, 0x6c6c)

// DTVCC service 1. Sequence 0 defines a visible window, sequence 1 clears it.
const digital = new Map([
  [15, [0x08, 0x2e, 0x98, 0x20, 0, 0, 1, 41, 0, ...Buffer.from('Bonjour')]],
  [90, [0x42, 0x22, 0x88, 1]],
])

// Second field, second channel. A distinct screen even when the language
// matches CC1. The extended service below likewise shares French with SERVICE1.
const cc4 = new Map(
  [0x1d20, 0x1d20, 0x1d2e, 0x1d2e, 0x1c70, 0x1c70, 0x576f, 0x726c, 0x6400, 0x1d2f, 0x1d2f].map(
    (word, i) => [6 + i, word],
  ),
)
cc4.set(90, 0x1d2c)
cc4.set(91, 0x1d2c)

function captionSei(frame, extended) {
  const triples = [...cc1.get(frame)]
  const packet = [...(digital.get(frame) ?? [])]
  if (extended) {
    const pair = cc4.get(frame)
    if (pair) triples.push(0xfd, parity(pair >> 8), parity(pair & 0x7f))
    if (frame === 15) {
      packet.push(0xed, 63, 0x98, 0x20, 0, 0, 1, 41, 0, ...Buffer.from('Salut!'), 0)
      packet[0] = packet.length / 2
    } else if (frame === 90) {
      packet.push(0xe2, 63, 0x88, 1)
      packet[0] = 0x40 | (packet.length / 2)
    }
  }
  for (let i = 0; i < packet.length; i += 2)
    triples.push(i === 0 ? 0xff : 0xfe, packet[i], packet[i + 1])
  // ITU-T T.35 registered user data. Each triple starts with a marker
  // byte, so adjacent zeros never form a start code in these payloads.
  const body = [
    0xb5,
    0,
    0x31,
    ...Buffer.from('GA94'),
    3,
    0x40 | (triples.length / 3),
    0xff,
    ...triples,
    0xff,
  ]
  return Buffer.from([0, 0, 0, 1, 6, 4, body.length, ...body, 0x80])
}

function insertCaptions(video, extended) {
  const aud = Buffer.of(0, 0, 0, 1, 9)
  const parts = []
  let previous = 0
  let frame = 0
  for (let i = video.indexOf(aud); i >= 0; i = video.indexOf(aud, i + aud.length)) {
    if (cc1.has(frame)) {
      // x264 writes a single byte after the access unit delimiter header.
      const offset = i + aud.length + 1
      parts.push(video.subarray(previous, offset), captionSei(frame, extended))
      previous = offset
    }
    frame++
  }
  if (frame !== 180) throw new Error('Expected 180 AVC access units')
  return Buffer.concat([...parts, video.subarray(previous)])
}

export function serveCaptions(routes, dir, tsRepeats = 1, extended = false) {
  const video = execFileSync('ffmpeg', [
    '-v',
    'error',
    '-f',
    'lavfi',
    '-i',
    'testsrc2=s=160x90:r=30:d=6',
    '-c:v',
    'libx264',
    '-threads:v',
    '1',
    '-preset',
    'veryfast',
    '-profile:v',
    'high',
    '-level:v',
    '3.0',
    '-bf',
    '0',
    '-g',
    '60',
    '-sc_threshold',
    '0',
    '-x264-params',
    'aud=1',
    '-f',
    'h264',
    'pipe:1',
  ])
  execFileSync(
    'ffmpeg',
    [
      '-v',
      'error',
      '-y',
      '-fflags',
      '+genpts',
      '-r',
      '30',
      '-f',
      'h264',
      '-i',
      'pipe:0',
      '-f',
      'lavfi',
      '-i',
      'sine=f=440:r=48000:d=6',
      '-map',
      '0:v',
      '-map',
      '1:a',
      '-c:v',
      'copy',
      '-c:a',
      'aac',
      '-threads:a',
      '1',
      '-f',
      'tee',
      '[f=hls:hls_time=2:hls_list_size=0]captions.m3u8|' +
        '[f=hls:hls_time=2:hls_list_size=0:hls_segment_type=fmp4:hls_fmp4_init_filename=cc-init.mp4]frag.m3u8',
    ],
    { cwd: dir, input: insertCaptions(video, extended) },
  )

  const hls = 'application/vnd.apple.mpegurl'
  const read = (file) => readFileSync(resolve(dir, file))
  const serve = (file, type, body = read(file)) =>
    routes.set('/' + file, (_, res) => res.writeHead(200, { 'Content-Type': type }).end(body))
  serve('cc-init.mp4', 'video/mp4')
  for (const [master, media, ext] of [
    ['cc', 'captions', 'ts'],
    ['cc-mp4', 'frag', 'm4s'],
  ]) {
    for (let i = 0; i < 3; i++)
      serve(media + i + '.' + ext, ext === 'ts' ? 'video/mp2t' : 'video/mp4')
    const name = media + '.m3u8'
    const list = read(name).toString()
    const cut = list.lastIndexOf('#EXTINF:')
    const reset = '#EXT-X-DISCONTINUITY\n'
    const start = list.indexOf('#EXTINF:')
    const end = list.indexOf('#EXT-X-ENDLIST')
    const cycle = list.slice(start, cut) + reset + list.slice(cut, end)
    // Reuse the same bytes and reset both media and caption clocks on each
    // repetition. The long VOD can force a seek beyond the buffered range.
    const cycles = Array(ext === 'ts' ? tsRepeats : 1).fill(cycle)
    serve(name, hls, list.slice(0, start) + cycles.join(reset) + list.slice(end))
    serve(
      master + '.m3u8',
      hls,
      `#EXTM3U
#EXT-X-VERSION:7
#EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID="cc",NAME="English",LANGUAGE="en",INSTREAM-ID="CC1"
#EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID="cc",NAME="French",LANGUAGE="fr",INSTREAM-ID="SERVICE1"
${extended ? '#EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID="cc",NAME="English alternate",LANGUAGE="en",INSTREAM-ID="CC4"\n#EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID="cc",NAME="French alternate",LANGUAGE="fr",INSTREAM-ID="SERVICE63"\n' : ''}#EXT-X-STREAM-INF:BANDWIDTH=500000,CODECS="avc1.64001e,mp4a.40.2",CLOSED-CAPTIONS="cc"
${name}
`,
    )
  }
}
