// Compare streaming players under the same trouble. How and why: compare/METHOD.md.
//
//   npm run pack:web
//   node lab/compare/compare.mjs --out .lab/proof/network.csv
//
// Run the same command again to go on after a stop. The other players are in
// apps/site/.cache/bench, and apps/site/bench/README.md says how they get there.
//
//   --rounds 12   how many rounds the file will have
//   --jobs 3      sessions at once
//   --seed 1      what all chance follows from
//   --trial       measure on a busy computer as well. The site refuses such results
//   --formats, --conditions, --players     only these, with commas between them
//
// Next to network.csv it writes network.json, about the computer and the versions,
// and the folder network.raw with every picture and request of each session.
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import {
  appendFileSync,
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  writeFileSync,
} from 'node:fs'
import { join } from 'node:path'
import { parseArgs } from 'node:util'
import { gzipSync } from 'node:zlib'
import { busiest, describeMachine, otherLoad, stayAwake } from './machine.mjs'
import { measure } from './measure.mjs'
import { duration, name, planRound, timeLeft } from './plan.mjs'
import { code, openLab } from './session.mjs'

const { values: options } = parseArgs({
  options: {
    out: { type: 'string', default: '.lab/proof/network.csv' },
    rounds: { type: 'string', default: '12' },
    jobs: { type: 'string', default: '3' },
    seed: { type: 'string', default: '1' },
    trial: { type: 'boolean', default: false },
    formats: { type: 'string' },
    conditions: { type: 'string' },
    players: { type: 'string' },
  },
})
const { out, seed, trial } = options
const [rounds, jobs] = [Number(options.rounds), Number(options.jobs)]
const part = Object.fromEntries(
  ['formats', 'conditions', 'players'].map((key) => [key, options[key]?.split(',')]),
)
// Of the processors' time: what other work may take before a round, and everything
// together during a session.
const QUIET = 0.15
const BUSY = 0.35
// How often a session is tried before its result stands in any case.
const TRIES = 3

const COLUMNS = (
  'format,condition,round,player,first,open,waiting,seen,finished,height,wrong,' +
  'code,gzip,requests,at,took,busy,tries,error'
).split(',')
const [aboutFile, rawFolder] = ['.json', '.raw'].map((end) => out.replace(/\.csv$/, '') + end)
const sleep = (seconds) => new Promise((resolve) => setTimeout(resolve, seconds * 1000))
const say = (text) => console.log(`${new Date().toTimeString().slice(0, 8)}  ${text}`)
const percent = (share) => Math.round(share * 100) + '%'
const digest = (...bodies) => {
  const hash = createHash('sha256')
  for (const body of bodies) hash.update(body)
  return hash.digest('hex')
}
const git = (...args) => execFileSync('git', args, { encoding: 'utf8' }).trim()

/** Everything that has to stay the same while a file of results grows. */
async function describe(lab) {
  const { browser, players } = await lab.versions()
  const file = { 'hls.js': 'hls.js', 'dash.js': 'dash.js', 'Shaka Player': 'shaka.js' }
  const ours = [...code.keys()].filter((path) => /^(index\.js|assets\/)/.test(path))
  const about = ([player, version]) => [
    player,
    { version, sha256: digest(code.get(file[player] ?? 'video.js')) },
  ]
  const tools = [
    ...readdirSync('lab/compare')
      .filter((tool) => !/test|report|\.md$/.test(tool))
      .map((tool) => 'lab/compare/' + tool),
    'packages/xvp-web/tests/fault-origin.mjs',
    'packages/xvp-web/tests/picture-number.mjs',
  ]
  return {
    trial,
    rounds,
    jobs,
    seed,
    only: part,
    browser: 'Chrome ' + browser,
    machine: describeMachine(),
    players: {
      XVP: {
        version: JSON.parse(readFileSync('dist-web/package.json', 'utf8')).version,
        sha256: digest(...ours.map((path) => code.get(path))),
        commit: git('rev-parse', 'HEAD'),
      },
      ...Object.fromEntries(Object.entries(players).map(about)),
    },
    program: digest(...tools.map((tool) => readFileSync(tool))),
  }
}

/** A reason not to measure that is not a fault of this program. */
class Refusal extends Error {}

/** What an earlier run left in the files, or new files. */
function resume(now) {
  if (!existsSync(out)) {
    mkdirSync(rawFolder, { recursive: true })
    appendFileSync(out, COLUMNS.join() + '\n')
    writeAbout({ ...now, began: new Date().toISOString(), load: [], repeated: [] })
  }
  const about = JSON.parse(readFileSync(aboutFile, 'utf8'))
  const other = Object.keys(now).filter(
    (key) => key !== 'machine' && JSON.stringify(now[key]) !== JSON.stringify(about[key]),
  )
  if (other.length)
    throw new Refusal(`${out} was measured with other ${other.join(', ')}. Choose another --out.`)
  const [, ...lines] = readFileSync(out, 'utf8').trim().split('\n')
  const past = lines.map((line) => {
    const cells = line.split(',')
    const row = Object.fromEntries(COLUMNS.map((column, i) => [column, cells[i]]))
    return { ...row, took: Number(row.took) }
  })
  return { about, past }
}
const writeAbout = (about) => writeFileSync(aboutFile, JSON.stringify(about, null, 2) + '\n')

/** Wait until the computer has nothing else to do, and return how busy it is. Without
 * patience, refuse to begin instead. */
async function quiet(patient) {
  for (let minutes = 0; ; minutes++) {
    const load = await otherLoad(10)
    if (trial || load < QUIET) return load
    const work = `Other work takes ${percent(load)} of the processors, more than ${percent(QUIET)}.`
    if (!patient) throw new Refusal(`${work} Stop it first:\n${busiest()}`)
    if (minutes % 10 === 0) say(`${work} Waiting for it to end.`)
    await sleep(50)
  }
}

const cell = (value) =>
  (typeof value === 'number' ? String(Math.round(value * 100) / 100) : (value ?? '')).replace(
    /[,"\n]/g,
    ' ',
  )

/** Run a session until it is valid, and write it down. */
async function complete(lab, one, about) {
  for (let tries = 1; ; tries++) {
    const session = await lab.run(one, { seed, attempt: tries })
    const { broke, busy } = session
    const reason = broke ?? (!trial && busy > BUSY && `The computer was ${percent(busy)} busy`)
    const file =
      [one.format, one.condition, one.round, one.player.replace(/\W/g, ''), tries].join('-') +
      '.json.gz'
    writeFileSync(join(rawFolder, file), gzipSync(JSON.stringify(session)))
    if (reason && tries < TRIES) {
      about.repeated.push({ ...one, tries, at: session.at, reason })
      writeAbout(about)
      say(`Once more: ${name(one)}. ${reason}`)
      continue
    }
    const row = { ...one, ...measure(session), ...lab.size(session.files), at: session.at }
    Object.assign(row, { requests: session.requests.length, took: session.took, busy, tries })
    row.error ||= broke ?? ''
    appendFileSync(out, COLUMNS.map((column) => cell(row[column])).join() + '\n')
    return row
  }
}

stayAwake()
const lab = await openLab()
try {
  if (!existsSync(out)) await quiet(false)
  const { about, past } = resume(await describe(lab))
  const done = new Set(past.map(name))
  const plan = Array.from({ length: rounds }, (_, i) =>
    planRound(i + 1, { seed, ...part }).filter((one) => !done.has(name(one))),
  )
  const left = () => duration(timeLeft(plan.flat(), past, jobs) ?? (plan.flat().length * 60) / jobs)
  say(`${plan.flat().length} sessions, ${past.length} done before. About ${left()}`)
  let missing = 0
  for (const [i, sessions] of plan.entries()) {
    if (!sessions.length) continue
    const load = await quiet(true)
    about.load.push({
      round: i + 1,
      began: new Date().toISOString(),
      before: Number(load.toFixed(3)),
    })
    writeAbout(about)
    say(`Round ${i + 1} of ${rounds}. Other work takes ${percent(load)}`)
    const worker = async () => {
      for (let one = sessions.shift(); one; one = sessions.shift()) {
        try {
          const row = await complete(lab, one, about)
          past.push(row)
          const [first, waits] = [row.first, row.waiting].map((ms) =>
            ((ms ?? NaN) / 1000).toFixed(2),
          )
          say(
            `${name(one)}  first ${first} s, waits ${waits} s, sees ${row.seen}, ` +
              `${percent(row.busy)} busy${row.error && '. ' + row.error}  (${left()} left)`,
          )
        } catch (error) {
          // The browser did not even start. The next run of this command does it.
          missing++
          say(`Left out: ${name(one)}. ${error.message.split('\n')[0]}`)
        }
      }
    }
    await Promise.all(Array.from({ length: jobs }, worker))
  }
  if (missing) say(`${missing} sessions are missing. Run the same command again.`)
  else {
    writeAbout({ ...about, ended: about.ended ?? new Date().toISOString() })
    say(`All ${past.length} sessions are in ${out}`)
  }
} catch (error) {
  if (!(error instanceof Refusal)) throw error
  console.error(error.message)
  process.exitCode = 1
} finally {
  lab.close()
}
