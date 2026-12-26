// The table of a comparison, and the sizes of the apps.
import { readFileSync } from 'node:fs'
import { deflateRawSync, inflateRawSync } from 'node:zlib'
import { compare, median } from '../../compare/report.mjs'
import { MEASURES, ROUNDS, SETUPS } from './plan.mjs'

const number = (value) =>
  value === undefined
    ? ''
    : !Number.isFinite(value)
      ? 'never'
      : value >= 100
        ? Math.round(value).toLocaleString('en')
        : String(Math.round(value * 10) / 10)

/** The rows of the table: each contestant with its middle and its range, and what the difference is worth. */
export function evaluate(rows, measures = MEASURES) {
  return measures.flatMap(([scene, value, name, rule]) => {
    const values = (setup) =>
      rows
        .filter((it) => it.scene === scene && it.setup === setup)
        // Whoever fails has not come at all. Left out, a failure would look good.
        .map((it) => [it.round, it.ok ? it[value] : rule.better === 1 ? 0 : Infinity])
        .filter(([, it]) => it !== undefined)
    const all = Object.fromEntries(Object.keys(SETUPS).map((setup) => [setup, values(setup)]))
    if (!Object.values(all).some((it) => it.length)) return []
    return [{ name, unit: rule.unit, values: all, verdicts: judgeAll(rule, all) }]
  })
}

/** XVP against each other one: better or worse only if every round says so and somebody could notice it. */
function judgeAll(rule, { xvp, ...others }) {
  return Object.fromEntries(
    Object.entries(others)
      .filter(([, theirs]) => rule.better && theirs.length && xvp.length)
      .map(([setup, theirs]) => {
        const { difference, noticeable } = compare(rule, xvp, theirs)
        const other = new Map(theirs)
        const signs = xvp
          .filter(([round]) => other.has(round))
          .map(([round, own]) => Math.sign(own - other.get(round)))
        const isSure = signs.length >= ROUNDS && signs.every((it) => it === signs[0] && it !== 0)
        const verdict =
          !isSure || !noticeable
            ? 'even'
            : Math.sign(difference) === rule.better
              ? 'better'
              : 'worse'
        return [setup, { verdict: signs.length < ROUNDS ? 'too few rounds' : verdict, difference }]
      }),
  )
}

export function printReport(rows) {
  if (!rows.length) return console.log('Nothing was measured yet.')
  const { about } = rows[0]
  const versions = Object.assign({}, ...rows.map((it) => it.versions))
  const busy = Math.max(...rows.map((it) => it.busy))
  console.log(`Android ${about.release} (API ${about.level}), ${about.model}, ${about.print}`)
  console.log(
    `XVP of this repository, Media3 ${versions.media3}. The computer was at most ${Math.round(busy * 100)}% busy in a run.`,
  )
  if (about.isEmulator)
    console.log(
      '\n**An emulator. Its decoders run on the processor of the computer. This says nothing about phones.**',
    )
  if (rows.some((it) => it.trial))
    console.log('\n**A trial. The computer was not quiet, and nothing here counts.**')
  const names = Object.values(SETUPS).map(({ label }) => label)
  console.log(
    `\n| | ${names.join(' | ')} | Against Media3 | Against Media3, tuned |\n| --- | ${names.map(() => '---:').join(' | ')} | --- | --- |`,
  )
  for (const { name, unit, values, verdicts } of evaluate(rows)) {
    const cells = Object.values(values).map((it) => {
      const own = it.map(([, value]) => value)
      return own.length
        ? `${number(median(own))} (${number(Math.min(...own))} to ${number(Math.max(...own))})`
        : ''
    })
    const words = ['media3', 'media3-tuned'].map((it) =>
      verdicts[it] ? `${verdicts[it].verdict} (${number2(verdicts[it].difference)})` : '',
    )
    console.log(`| ${name}${unit && `, ${unit}`} | ${cells.join(' | ')} | ${words.join(' | ')} |`)
  }
  const failed = rows.filter((it) => !it.ok)
  console.log(`\n${rows.length} runs, ${failed.length} failed.`)
  for (const it of failed)
    console.log(`- Round ${it.round + 1}, ${it.scene}, ${SETUPS[it.setup].label}: ${it.why}`)
}

const number2 = (value) => (value > 0 ? '+' : value < 0 ? '−' : '') + number(Math.abs(value))

/** The files in an APK, without a library for it: name, size, size inside of the package. */
export function entries(apk) {
  const data = readFileSync(apk)
  let at = data.lastIndexOf(Buffer.from([0x50, 0x4b, 5, 6]))
  const count = data.readUInt16LE(at + 10)
  at = data.readUInt32LE(at + 16)
  return Array.from({ length: count }, () => {
    const [method, packed, size] = [
      data.readUInt16LE(at + 10),
      data.readUInt32LE(at + 20),
      data.readUInt32LE(at + 24),
    ]
    const [nameLength, extra, comment] = [
      data.readUInt16LE(at + 28),
      data.readUInt16LE(at + 30),
      data.readUInt16LE(at + 32),
    ]
    const name = data.toString('utf8', at + 46, at + 46 + nameLength)
    const local = data.readUInt32LE(at + 42)
    const from = local + 30 + data.readUInt16LE(local + 26) + data.readUInt16LE(local + 28)
    const body = data.subarray(from, from + packed)
    at += 46 + nameLength + extra + comment
    return { name, size, packed, content: method ? inflateRawSync(body) : body }
  })
}

/** What each player adds to the app without one. A store sends every file compressed, whatever the package does. */
export function printSizes(apk) {
  const kinds = {
    'Machine code': /^lib\//,
    'Code of Android': /\.dex$/,
    Resources: /^res\/|resources\.arsc/,
    'All else': /./,
  }
  const weigh = (app) => {
    const files = entries(apk(app))
    const parts = {}
    for (const it of files) {
      const kind = Object.keys(kinds).find((name) => kinds[name].test(it.name))
      const part = (parts[kind] ??= { installed: 0, sent: 0 })
      part.installed += it.packed
      part.sent += deflateRawSync(it.content, { level: 9 }).length
    }
    return { file: readFileSync(apk(app)).length, parts }
  }
  const [none, xvp, media3] = ['none', 'xvp', 'media3'].map(weigh)
  const more = (own, kind, what) => (own.parts[kind]?.[what] ?? 0) - (none.parts[kind]?.[what] ?? 0)
  const row = (label, value) =>
    console.log(
      `| ${label} | ${[xvp, media3].map((it) => value(it).toLocaleString('en')).join(' | ')} |`,
    )
  console.log(
    'What it adds to a minified app, in bytes, for arm64-v8a.\n\n| | XVP | Media3 |\n| --- | ---: | ---: |',
  )
  row('The package on the device', (it) => it.file - none.file)
  row('The download, each file compressed', (it) =>
    Object.keys(kinds).reduce((sum, kind) => sum + more(it, kind, 'sent'), 0),
  )
  for (const kind of Object.keys(kinds)) row(`Download: ${kind}`, (it) => more(it, kind, 'sent'))
}
