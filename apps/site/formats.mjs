// Which files play on each platform, from src/formats.csv, and what XVP plays without
// FFmpeg on the platforms where somebody has recorded that, from
// src/formats-without-ffmpeg.csv.
import assert from 'node:assert/strict'
import { readRuns } from './results.mjs'

// One row per platform, file, player and round. See bench/README.md.
const rows = readRuns('formats.csv')
const LIGHT = 'XVP without FFmpeg'
const light = (readRuns('formats-without-ffmpeg.csv') ?? [])
  .filter(({ player }) => player === 'XVP')
  .map((row) => ({ ...row, player: LIGHT }))
const files = [
  ...new Map(rows.map(({ file, container, video, audio }) => [file, [container, video, audio]])),
]
const rounds = Math.max(...rows.map(({ round }) => Number(round)))

// XVP first, then the players it was compared with on that platform. The pages show a
// platform as soon as the table has rows of XVP from there.
const platforms = [
  {
    id: 'web',
    name: 'Web',
    label: 'Web',
    players: ['XVP', 'Shaka Player', 'Video.js', 'Native video'],
    method: `Each run played the file from memory in a new headless Chrome 159.0.8154.113 process, ${rounds} times per player. XVP Web 0.3.1 opened the File object and loaded its optional FFmpeg decoder when the browser had none. We also ran XVP with FFmpeg turned off. Shaka Player 5.3.9, Video.js 8.24.2 and a plain video element read a blob URL with the file’s standard MIME type. We read the picture from each player’s canvas or video element and the sound from its Web Audio output.`,
  },
  {
    id: 'macos',
    name: 'macOS',
    label: 'macOS',
    players: ['XVP', 'AVPlayer'],
    method: `Each run played the file from disk in a Swift test process, ${rounds} times per player. XVP Apple 0.3.0 read the common containers itself, gave their picture and sound to the system’s decoders, and used FFmpeg for the rest. For “XVP without FFmpeg” we turned that last step off. AVPlayer opened the same file directly. We read the picture and the sound that each player handed to the system for output. This Mac decodes AV1 in hardware. On a Mac without that, XVP used FFmpeg for AV1, and AVPlayer played the AV1 file in MP4 without a picture.`,
  },
  {
    id: 'ios',
    name: 'iOS',
    label: 'iOS Simulator',
    players: ['XVP', 'AVPlayer'],
    method: `The same test and the same SDK as on macOS, run ${rounds} times per player on an iPhone 17e simulator with iOS 27.3. The simulator’s AVPlayer opened fewer containers than the Mac’s and showed no picture for ProRes or AV1. XVP played those files with FFmpeg.`,
  },
  {
    id: 'tvos',
    name: 'tvOS',
    label: 'tvOS Simulator',
    players: ['XVP', 'AVPlayer'],
    method: `The same test and the same SDK again, run ${rounds} times per player on an Apple TV 4K (3rd generation) simulator with tvOS 27.3. Every file gave the same result as on the iPhone simulator.`,
  },
  {
    id: 'android',
    name: 'Android',
    label: 'Android emulator',
    players: ['XVP', 'ExoPlayer'],
    method: `Each run played the file from the test app’s own storage on an arm64 emulator with Android 17, ${rounds} times per player. XVP Android 0.1.0 played without the add-on for FFmpeg. We read its picture from the video surface and its sound from what the device played. ExoPlayer is Media3 1.11.1, recorded before that on the same kind of emulator. The emulator’s hardware H.264 decoder failed on the files we tried, so ExoPlayer used the system’s software video decoders, and we read its sound after decoding.`,
  },
]
assert.deepEqual(
  [...new Set(rows.map(({ platform }) => platform))],
  platforms.map(({ id }) => id),
)
const recorded = (platform, player) =>
  rows.some((row) => row.platform === platform && row.player === player)
assert.equal(
  rows.length,
  files.length *
    rounds *
    platforms.reduce(
      (sum, { id, players }) => sum + players.filter((player) => recorded(id, player)).length,
      0,
    ),
)
const tested = platforms.filter(({ id }) => recorded(id, 'XVP'))
/** Platforms where nobody has run XVP through this test yet. The pages say so. */
export const untested = platforms.filter((one) => !tested.includes(one)).map(({ id }) => id)

// A file counts only when every round showed the picture and played the sound.
function outcome(platform, file, player) {
  const runs = [...rows, ...light].filter(
    (row) => row.platform === platform && row.file === file && row.player === player,
  )
  assert.ok(
    player === LIGHT ? runs.length : runs.length === rounds,
    `${platform} ${file} ${player}`,
  )
  const [picture, sound] = ['picture', 'sound'].map((what) =>
    runs.every((row) => row[what] === '1'),
  )
  return picture && sound ? 'Both' : picture ? 'Picture only' : sound ? 'Sound only' : 'Neither'
}

const results = tested.map((platform) => {
  const [xvp, ...others] = platform.players
  const lighter = light.some((row) => row.platform === platform.id) ? [LIGHT] : []
  return {
    ...platform,
    players: [xvp, ...lighter, ...others].map((name) => {
      const outcomes = files.map(([file]) => outcome(platform.id, file, name))
      return { name, outcomes, played: outcomes.filter((value) => value === 'Both').length }
    }),
  }
})
const rivals = ({ players }) => players.filter(({ name }) => !name.startsWith('XVP'))
const containers = new Set(files.map(([, [container]]) => container)).size

const verdict = (result) => {
  const best = Math.max(...rivals(result).map(({ played }) => played))
  const [{ played }] = result.players
  return played > best ? 'better' : played < best ? 'worse' : 'tie'
}
/** How XVP did on each platform against the best other player, for the overview. */
export const formatResults = results.map((result) => {
  const [best] = rivals(result).toSorted((a, b) => b.played - a.played)
  return {
    id: result.id,
    label: result.label,
    verdict: verdict(result),
    ours: result.players[0].played,
    theirs: best.played,
    other: best.name,
  }
})
/** The files of the test and what every player did with them, for other pages. */
export const formatTest = { files, containers, results }
/** How often each file was played by each player, and how many runs that makes. */
export { rounds as formatRounds }
export const formatRuns = { all: rows.length, light: light.length }
