// The films of the comparison. Each picture says in its lowest twelfth who it is, so nobody has to believe a player.
// 18 columns: white, black, 12 bits of its number, 2 of the film and 2 of the quality, the lowest bit first.
import { execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, renameSync, rmSync } from 'node:fs'
import { join } from 'node:path'

export const RATE = 30
export const SEGMENT = 4
const COLUMNS = 18

/** The long film in three qualities, best first, and three short ones for the queue. */
export const QUALITIES = [
  { height: 1080, bits: 5000 },
  { height: 720, bits: 2500 },
  { height: 360, bits: 800 },
]
const LONG = { film: 0, seconds: 120 }
const SHORT = [
  { film: 1, seconds: 8 },
  { film: 2, seconds: 20 },
  { film: 3, seconds: 20 },
]

function marked(height, film, quality) {
  const width = (height * 16) / 9
  const [top, tall] = [Math.floor((height * 11) / 12), Math.ceil(height / 12)]
  const box = (column, color, when = '') =>
    `drawbox=x=${Math.floor((column * width) / COLUMNS)}:y=${top}:w=${Math.ceil(width / COLUMNS)}:h=${tall}:t=fill:color=${color}${when}`
  const fixed = (from, value) =>
    [0, 1].filter((bit) => (value >> bit) & 1).map((bit) => box(from + bit, 'white'))
  return [
    `drawbox=x=0:y=${top}:w=${width}:h=${tall}:t=fill:color=black`,
    box(0, 'white'),
    ...Array.from({ length: 12 }, (_, bit) =>
      box(bit + 2, 'white', `:enable='mod(floor(n/${2 ** bit}),2)'`),
    ),
    ...fixed(14, film),
    ...fixed(16, quality),
  ].join(',')
}

function encode(out, { film, seconds }, quality) {
  const { height, bits } = QUALITIES[quality]
  // Noise as in a real film, because without it neither the bits nor the decoder have anything to do.
  const picture = `testsrc2=size=${(height * 16) / 9}x${height}:rate=${RATE}:duration=${seconds},hue=h=${film * 90},noise=alls=8:allf=t`
  const sound = `sine=frequency=${440 + film * 110}:beep_factor=2:sample_rate=48000:duration=${seconds}`
  const video = `-c:v libx264 -preset veryfast -profile:v high -pix_fmt yuv420p -bf 2 -g ${2 * RATE} -keyint_min ${2 * RATE} -sc_threshold 0`
  const rate = `-b:v ${bits}k -maxrate ${bits}k -bufsize ${2 * bits}k`
  run(
    [
      '-f',
      'lavfi',
      '-i',
      `${picture},${marked(height, film, quality)}`,
      '-f',
      'lavfi',
      '-i',
      sound,
    ],
    `${video} ${rate} -x264-params open-gop=0 -c:a aac -b:a 128k -ac 2 -movflags +faststart`.split(
      ' ',
    ),
    [out],
  )
}

function run(...words) {
  execFileSync('ffmpeg', ['-v', 'error', '-nostdin', '-y', '-threads', '4', ...words.flat()], {
    stdio: 'inherit',
  })
}

/** Makes what is missing in `folder`: long.mp4, short1-3.mp4, and the long film as master.m3u8 and manifest.mpd. */
export function makeFilms(folder) {
  mkdirSync(folder, { recursive: true })
  const make = (name, action) => {
    if (existsSync(join(folder, name))) return
    const temporary = join(folder, `new-${name}`)
    action(temporary)
    renameSync(temporary, join(folder, name))
  }
  QUALITIES.forEach(({ height }, quality) =>
    make(`long-${height}.mp4`, (out) => encode(out, LONG, quality)),
  )
  SHORT.forEach((film) => make(`short${film.film}.mp4`, (out) => encode(out, film, 0)))
  if (existsSync(join(folder, 'manifest.mpd'))) return
  rmSync(join(folder, 'parts'), { recursive: true, force: true })
  // One set of segments for both kinds of stream, with the sound as a track of its own.
  run(
    QUALITIES.flatMap(({ height }) => ['-i', join(folder, `long-${height}.mp4`)]),
    QUALITIES.flatMap((_, i) => ['-map', `${i}:v`]),
    [
      '-map',
      '0:a',
      '-c',
      'copy',
      '-f',
      'dash',
      '-seg_duration',
      SEGMENT,
      '-use_template',
      1,
      '-use_timeline',
      0,
    ],
    [
      '-adaptation_sets',
      'id=0,streams=v id=1,streams=a',
      '-hls_playlist',
      1,
      '-hls_master_name',
      'master.m3u8',
    ],
    [join(folder, 'manifest.mpd')],
  )
}
