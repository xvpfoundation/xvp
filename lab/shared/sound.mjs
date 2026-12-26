// Compare our sound decoders with FFmpeg's, sample by sample. The streams are made
// up: the decoder answers its own questions with random values and writes them down,
// so together they use every part of a format. They have no noise, because every
// decoder makes its own.
//
//   npm run lab:sound -- --count 40
//
// FFmpeg reads a few rare parts differently than the standard says. Apple's decoder
// agrees with ours there, and these streams leave them out. The generator says where:
// `can_be_exact` and `is_exact` in crates/xvp-sound/src/ac3/block.rs.
import { execFile } from 'node:child_process'
import { mkdirSync, readdirSync } from 'node:fs'
import { availableParallelism } from 'node:os'
import { join } from 'node:path'
import { parseArgs, promisify } from 'node:util'

const run = promisify(execFile)
const { values: options } = parseArgs({
  options: {
    count: { type: 'string', default: '40' },
    ffmpeg: { type: 'string', default: 'ffmpeg' },
  },
})
// Both decoders count with 32 bits, and copies of a sound can be 28 times as loud as
// the original, with its rounding.
const ENOUGH = 90
const FOLDER = '.lab/sound'
// Channel modes 0 to 7 of both formats, and what Blu-rays have: four in the back.
const modes = Array.from({ length: 8 }, (_, mode) => mode)
const KINDS = [
  ...modes.map((mode) => [`ac3,${mode}`]),
  ...modes.map((mode) => [`eac3,${mode}`]),
  ['eac3,7', '6656'],
]

await run('cargo', ['build', '--release', '-p', 'xvp-sound', '--features', 'lab', '--examples'])
const example = (name) => join(process.env.CARGO_TARGET_DIR ?? 'target', 'release/examples', name)

/** Decibels between the sound and the difference, in the worst channel. */
async function compare(path) {
  const other = path + '.f32'
  await run(options.ffmpeg, ['-v', 'error', '-y', '-i', path, '-f', 'f32le', other])
  const { stdout } = await run(example('decode'), [path, other])
  if (!stdout.includes(' 0 failed') || stdout.includes(' samples here')) return -Infinity
  const levels = [...stdout.matchAll(/([\d.-]+|-?inf|NaN) dB/g)].map(([, level]) =>
    level === 'inf' || level === 'NaN' ? Infinity : Number(level),
  )
  return levels.length ? Math.min(...levels) : -Infinity
}

let failed = 0
for (const kind of KINDS) {
  const folder = join(FOLDER, kind.join('-').replace(',', '-'))
  mkdirSync(folder, { recursive: true })
  await run(example('invent'), [folder, options.count, ...kind])
  // An earlier run can have left more of them.
  const names = readdirSync(folder).filter(
    (name) => /^\d+[^.]*\.e?ac3$/.test(name) && parseInt(name) < options.count,
  )
  const results = []
  const work = names.values()
  const worker = async () => {
    for (const name of work) results.push([name, await compare(join(folder, name))])
  }
  await Promise.all(Array.from({ length: availableParallelism() / 2 }, worker))
  const different = results.filter(([, level]) => !(level >= ENOUGH))
  failed += different.length
  const least = Math.min(...results.map(([, level]) => level))
  console.log(
    kind.join(' + '),
    `${names.length - different.length} of ${names.length} alike, at least ${least.toFixed(0)} dB`,
  )
  for (const [name, level] of different) console.log('  ', join(folder, name), level, 'dB')
}
process.exitCode = failed ? 1 : 0
