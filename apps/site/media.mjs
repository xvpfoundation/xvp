import { execFileSync } from 'node:child_process'
import { mkdirSync, statSync, copyFileSync, renameSync, writeFileSync } from 'node:fs'
import { out } from './lib/out.mjs'

const film = '../../samples/night-signal.mp4'
const narration = '../../samples/showcase/narrated.m4a'
const arabic = '../../samples/showcase/narrated-ar.srt'

// Keep each encode small enough to serve as a single static asset.
// Preserve the original URL for direct links and the no-script fallback.
export const qualities = [
  { height: 1080, rate: 2660 },
  { height: 720, rate: 2600 },
  { height: 480, rate: 1150 },
  { height: 360, rate: 680 },
].map((level) => ({
  ...level,
  file: level.height === 720 ? 'night-signal.mp4' : `night-signal-${level.height}.mp4`,
}))

export function buildMedia() {
  mkdirSync('.cache', { recursive: true })
  const inputs = Math.max(
    ...[film, narration, arabic, 'media.mjs'].map((path) => statSync(path).mtimeMs),
  )
  const encodes = qualities.map(({ height, rate, file }) => [
    file,
    [
      '-i',
      film,
      '-i',
      narration,
      '-i',
      arabic,
      '-map',
      '0:v:0',
      '-map',
      '0:a',
      '-map',
      '1:a',
      '-map',
      '0:s:0',
      '-map',
      '2:s:0',
      '-map_chapters',
      '0',
      '-c:s:0',
      'copy',
      '-c:s:1',
      'mov_text',
      '-metadata:s:s:1',
      'language=ara',
      '-metadata:s:s:1',
      'handler_name=العربية',
      '-c:a',
      'aac',
      '-b:a',
      '128k',
      // Copy both narration mixes at their original quality. Keep music as the default.
      '-c:a:2',
      'copy',
      '-c:a:3',
      'copy',
      '-disposition:a:2',
      '0',
      '-disposition:a:3',
      '0',
      '-vf',
      `scale=-2:${height},setsar=1`,
      '-c:v',
      'libx264',
      '-crf',
      '22',
      '-g',
      '48',
      '-maxrate',
      rate + 'k',
      '-bufsize',
      2 * rate + 'k',
      '-movflags',
      '+faststart',
    ],
  ])
  for (const [file, args] of [
    ...encodes,
    // One small frame per second. The player requests the sheet only when scrubbing.
    [
      'seek.jpg',
      ['-i', film, '-vf', 'fps=1,scale=160:90,tile=10x6', '-frames:v', '1', '-q:v', '4'],
    ],
  ]) {
    const cache = '.cache/' + file
    if (!(statSync(cache, { throwIfNoEntry: false })?.mtimeMs >= inputs)) {
      const temp = '.cache/new-' + process.pid + '-' + file
      execFileSync('ffmpeg', ['-loglevel', 'error', '-y', ...args, temp])
      renameSync(temp, cache)
    }
    copyFileSync(cache, out + '/' + file)
  }
}

export function writeFilmSizes() {
  mkdirSync('.cache', { recursive: true })
  const sizes = Object.fromEntries(
    qualities.map(({ file }) => ['/' + file, statSync(out + '/' + file).size]),
  )
  writeFileSync('.cache/film-size.js', 'export default ' + JSON.stringify(sizes) + '\n')
}

/** Where the picture of each second is on the sheet, for the timeline of the player. */
export function writePreviews() {
  const time = (second) => new Date(second * 1000).toISOString().slice(11, 23)
  const cues = Array.from({ length: 60 }, (_, second) => {
    const [x, y] = [(second % 10) * 160, Math.floor(second / 10) * 90]
    return `${time(second)} --> ${time(second + 1)}\nseek.jpg#xywh=${x},${y},160,90\n`
  })
  writeFileSync(out + '/previews.vtt', ['WEBVTT\n', ...cues].join('\n'))
}
