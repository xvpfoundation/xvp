// The numbers on the benchmark page, counted again from the rows that a visitor can
// download. None of this uses the arithmetic of the page.
import assert from 'node:assert/strict'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'
import { madeUp } from './bench/made-up.mjs'
import { withoutFFmpeg } from './data/roadmap.mjs'
import { downloadGroups } from './downloads.mjs'
import { formatResults, formatRounds, formatTest } from './formats.mjs'
import { readNetwork } from './network.mjs'
import { parseRuns } from './results.mjs'

const src = (name) => readFileSync(fileURLToPath(new URL('./src/' + name, import.meta.url)), 'utf8')
const table = (text) => {
  const [names, ...rows] = text
    .trim()
    .split('\n')
    .map((line) => line.split(','))
  return rows.map((row) => Object.fromEntries(names.map((name, i) => [name, row[i]])))
}
const middle = (values) => {
  const all = values.toSorted((a, b) => a - b)
  return (all[Math.floor((all.length - 1) / 2)] + all[Math.ceil((all.length - 1) / 2)]) / 2
}
const parts = (html, pattern) => [...html.matchAll(pattern)].map((match) => match.slice(1))

const folder = mkdtempSync(join(tmpdir(), 'xvp-results-'))
test.after(() => rmSync(folder, { recursive: true }))
let files = 0
/** Made-up results in a file of their own, with some facts about them changed. */
function written(change = {}, rounds = 12) {
  const { csv, about } = madeUp(rounds)
  const file = join(folder, `network-${files++}.csv`)
  writeFileSync(file, csv)
  writeFileSync(file.replace('.csv', '.json'), JSON.stringify({ ...about, ...change }))
  return file
}
const counts = { madeUp: undefined }

/** The benchmark page, and the same page with made-up network results. */
async function page(name, network = '') {
  process.env.NETWORK_RESULTS = network
  const { default: pages } = await import(`./pages/benchmarks.mjs?${name}`)
  delete process.env.NETWORK_RESULTS
  const { body } = pages.benchmarks
  // A value and its unit stay on one line.
  return (typeof body === 'function' ? body({}) : body).replaceAll('\xa0', ' ')
}
const real = await page('real')
const madeUpFile = written()
const preview = await page('made-up', madeUpFile)

// A run counts with the middle of its four jumps.
const seek = (row) => middle([3375, 1375, 4625, 2125].map((at) => Number(row[`seek_${at}_ms`])))
const columns = {
  start: ['First picture', (row) => Number(row.startup_ms)],
  seek: ['Seeking', seek],
  memory: ['Memory', (row) => Number(row.memory_bytes) / 1e6],
  size: ['Code size', (row) => Number(row.sdk_bytes) / 1e6],
}
const setups = {
  web: 'Web file',
  'web-hls': 'Web HLS',
  'web-dash': 'Web DASH',
  apple: 'macOS file',
  'apple-hls': 'macOS HLS',
}
/** "0.65 s" and "650 ms" are the same, and as exact as their last digit. */
function close(text, value, about) {
  const [, number, decimals = '', unit] = /^(\d+(?:\.(\d+))?) (\w+)/.exec(text)
  const scale = unit === 's' ? 1000 : 1
  assert.ok(
    Math.abs(number * scale - value) <= 0.5001 * scale * 10 ** -decimals.length,
    [...about, text, value].join(' '),
  )
}
const section = (question) =>
  new RegExp(`<section class="chapter wrap" data-question="${question}"[^]*?</section>`).exec(
    real,
  )[0]
const numbers = (name) =>
  real.split(`<summary>${name}: every number</summary>`)[1].split('</table>')[0]

test('each number of the playback charts and tables is the middle of its runs', () => {
  const rows = table(src('playback.csv'))
  const players = new Set(rows.map((row) => row.platform + ',' + row.sdk))
  for (const [question, [name, read]] of Object.entries(columns)) {
    const seen = new Set()
    const middleOf = (platform, player) =>
      middle(rows.filter((row) => row.platform === platform && row.sdk === player).map(read))
    const figures = parts(section(question), /data-setup="([^"]+)">[^]*?<ol>([^]*?)<\/ol>/g)
    for (const [platform, bars] of figures) {
      const chart = parts(bars, /class="name">([^<]+)<[^]*?class="value">([^<]+)</g)
      for (const [player, text] of chart) {
        const value = middleOf(platform, player)
        if (text === 'Built in') assert.equal(value, 0)
        else close(text, value, [question, platform, player])
        seen.add(platform + ',' + player)
      }
      // The shortest bar is at the top, whoever it belongs to.
      const order = chart.map(([player]) => middleOf(platform, player))
      assert.deepEqual(
        order,
        order.toSorted((a, b) => a - b),
      )
    }
    assert.deepEqual(seen, players)

    const groups = parts(numbers(name), /colspan="\d">([^<]+)<([^]*?)<\/tbody>/g)
    assert.deepEqual(
      groups.map(([title]) => title),
      Object.values(setups),
    )
    for (const [title, lines] of groups) {
      const platform = Object.keys(setups).find((id) => setups[id] === title)
      for (const [player, text] of parts(
        lines,
        /<th scope="row">([^<]+)<\/th><td>([^<]+)<\/td>/g,
      )) {
        const value = middleOf(platform, player)
        if (text === 'Built in') assert.equal(value, 0)
        else close(text, value, [question, platform, player])
      }
    }
  }
})

test('seeks during playback count every run and keep the browser frame totals', () => {
  const html = real.split('id="motion"')[1]?.split('</table>')[0]
  assert.ok(html)
  const rows = table(src('motion.csv'))
  const groups = Map.groupBy(rows, (row) => row.browser + ' ' + row.stream)
  const shown = parts(html, /<tr><th scope="row">([^<]+)<\/th>(.*?)<\/tr>/g)
  assert.equal(shown.length, 4)
  for (const [name, cells] of shown) {
    const runs = groups.get(name)
    assert.equal(runs.length, 6)
    const totals = (key) => runs.reduce((n, row) => n + Number(row[key]), 0)
    const [picture, motion, drops] = parts(cells, /<td>(.*?)<\/td>/g).flat()
    close(picture, middle(runs.map(seek)), [name])
    const next = (row) => middle([3375, 1375, 4625, 2125].map((at) => Number(row[`next_${at}_ms`])))
    close(motion, middle(runs.map(next)), [name])
    assert.equal(drops.replaceAll(',', ''), totals('dropped') + ' of ' + totals('total'))
    groups.delete(name)
  }
  assert.equal(groups.size, 0)
  assert.match(real, /href="\/motion.csv" download/)
})

test('the overview has every result once, whether XVP is ahead or behind', () => {
  const glance = real.split('class="glance wrap"')[1].split('</section>')[0]
  const found = []
  for (const [count, verdict, column] of parts(
    glance,
    /<h3[^>]*><strong>(\d+)<\/strong> ([^<]+)<\/h3>([^]*?)(?=<h3|<\/div>)/g,
  )) {
    const links = parts(column, /<li><a href="#([^"]+)"/g).flat()
    assert.equal(links.length, Number(count), verdict)
    found.push(...links.map((link) => [link, verdict]))
  }
  const verdicts = new Set(found.map(([, verdict]) => verdict))
  for (const verdict of ['ahead', 'level', 'behind']) assert.ok(verdicts.has(verdict), verdict)
  const played = found.filter(([link]) => link === 'formats-title')
  assert.equal(played.length, formatResults.length)
  const charts = parts(real, /<div class="finding" id="([^"]+)" data-setup=/g).flat()
  assert.deepEqual(
    found
      .map(([link]) => link)
      .filter((link) => link !== 'formats-title')
      .toSorted(),
    charts.toSorted(),
  )
  // Each chart says in its table what the overview says about the best other player.
  const rows = table(src('playback.csv'))
  const words = {
    Ahead: 'ahead',
    Level: 'level',
    'Too uneven to tell': 'too uneven to tell',
    Behind: 'behind',
  }
  const prefixes = Object.fromEntries(
    Object.keys(columns).map((id) => [
      id,
      /<div class="finding" id="([^"]+)-web" data-setup="web"/.exec(section(id))[1],
    ]),
  )
  for (const [question, [name, read]] of Object.entries(columns))
    for (const [title, lines] of parts(numbers(name), /colspan="\d">([^<]+)<([^]*?)<\/tbody>/g)) {
      const platform = Object.keys(setups).find((id) => setups[id] === title)
      const others = [
        ...new Set(rows.filter((row) => row.platform === platform).map((row) => row.sdk)),
      ].filter((player) => player !== 'XVP')
      const value = (player) =>
        middle(rows.filter((row) => row.platform === platform && row.sdk === player).map(read))
      const [best] = others.toSorted((a, b) => value(a) - value(b))
      const line = lines.split(`<th scope="row">${best}</th>`)[1].split('</tr>')[0]
      const said = parts(line, /<td>([^<]*)<\/td>/g).at(-1)[0]
      const [, verdict] = found.find(([link]) => link === `${prefixes[question]}-${platform}`)
      assert.equal(words[said], verdict, [question, platform, best].join(' '))
    }
})

test('the page has no section for a comparison that was not made', () => {
  assert.equal(readNetwork('', join(folder, 'none.csv')), undefined)
  assert.equal(real.includes('id="network-title"'), Boolean(readNetwork('')))
})

test('results that do not count cannot be published', () => {
  for (const [change, rounds, reason] of [
    [{}, 12, /do not count/],
    [{ ...counts, trial: true }, 12, /do not count/],
    [{ ...counts, ended: undefined }, 12, /not complete/],
    [{ ...counts, rounds: 9 }, 9, /fewer than 10/],
  ])
    assert.throws(() => readNetwork('', written(change, rounds)), reason)
  assert.ok(readNetwork('', written(counts)).results.length)
  // A preview shows them and says so.
  assert.match(preview, /these numbers do not count/)
  assert.doesNotMatch(real, /do not count/)
})

const conditionNames = Object.fromEntries(
  parts(
    readFileSync(fileURLToPath(new URL('./pages/benchmarks.mjs', import.meta.url)), 'utf8')
      .split('const conditions = {')[1]
      .split('\n}')[0],
    /(\w+): '([^']+)'/g,
  ),
)

test('each number of the network comparison is the middle of the rows that it names', () => {
  const rows = table(readFileSync(madeUpFile, 'utf8'))
  const groups = parts(
    preview.split('<summary>Network trouble: every number</summary>')[1].split('</table>')[0],
    /colspan="6">(HLS|DASH), ([^<]+)<([^]*?)<\/tbody>/g,
  )
  let checked = 0
  for (const [format, title, lines] of groups) {
    const condition = Object.keys(conditionNames).find(
      (id) => conditionNames[id].toLowerCase() === title,
    )
    for (const [player, line] of parts(lines, /<th scope="row">([^<]+)<\/th>([^]*?)<\/tr>/g)) {
      const own = rows.filter(
        (row) =>
          row.format === format.toLowerCase() &&
          row.condition === condition &&
          row.player === player,
      )
      const [finished, ...cells] = parts(line, /<td>([^<]*)/g).map(([cell]) => cell.trim())
      assert.equal(finished, `${own.filter((row) => row.finished === '1').length} of ${own.length}`)
      for (const [index, [column, unit, step]] of [
        ['waiting', 1000],
        ['seen', 10, 0.1],
        ['first', 1000],
        ['height', 1, 1],
      ].entries()) {
        const value = middle(
          own.map((row) => (row[column] === '' ? Infinity : Number(row[column]))),
        )
        if (value === Infinity) assert.equal(cells[index], 'Never')
        else
          assert.ok(
            Math.abs(parseFloat(cells[index]) - value / unit) <=
              0.51 * (step ?? (value < 9950 ? 0.1 : 1)),
            [format, condition, player, column, cells[index], value].join(' '),
          )
      }
      checked++
    }
  }
  assert.equal(checked, new Set(rows.map((row) => row.format + row.condition + row.player)).size)
})

test('the network overview counts every condition once', () => {
  const rows = table(readFileSync(madeUpFile, 'utf8'))
  const tests = new Set(rows.map((row) => row.format + row.condition)).size
  const [counted] = parts(preview, /<p class="trouble">([^]*?)<\/p>/g)
  const all = parts(counted[0], /<strong>(\d+)<\/strong> (\w+)/g)
  assert.deepEqual(
    all.map(([, verdict]) => verdict),
    ['ahead', 'level', 'behind'],
  )
  assert.equal(
    all.reduce((sum, [count]) => sum + Number(count), 0),
    tests * 5,
  )
})

test('the overview says ahead only where XVP plays more files', () => {
  const rows = table(src('formats.csv'))
  const names = [...new Set(rows.map((row) => row.file))]
  const plays = (platform, player) =>
    names.filter((file) =>
      rows
        .filter((row) => row.platform === platform && row.player === player && row.file === file)
        .every((row) => row.picture === '1' && row.sound === '1'),
    ).length
  for (const { id, verdict, ours, theirs } of formatResults) {
    const players = new Set(rows.filter((row) => row.platform === id).map((row) => row.player))
    players.delete('XVP')
    assert.equal(ours, plays(id, 'XVP'))
    assert.equal(theirs, Math.max(...[...players].map((player) => plays(id, player))))
    assert.equal(verdict, ours > theirs ? 'better' : ours < theirs ? 'worse' : 'tie')
  }
})

test('the roadmap counts the same files as the test without FFmpeg', () => {
  const rows = table(src('formats-without-ffmpeg.csv'))
  for (const { name, whole, silent, none } of withoutFFmpeg) {
    const id = name === 'Mac' ? 'macos' : 'web'
    const { players } = formatTest.results.find((result) => result.id === id)
    const runs = rows.filter((row) => row.platform === id && row.player === 'XVP')
    for (const [file] of formatTest.files) {
      const rounds = runs.filter((row) => row.file === file).map((row) => row.round)
      assert.equal(new Set(rounds).size, formatRounds, file)
    }
    const { outcomes } = players.find((player) => player.name === 'XVP without FFmpeg')
    const count = (result) => outcomes.filter((value) => value === result).length
    assert.equal(count('Both'), whole, name)
    assert.equal(count('Picture only'), silent, name)
    assert.equal(count('Neither'), none, name)
  }
})

test('the MP4 download and startup tests counted the same code', () => {
  const runs = table(src('playback.csv')).filter((row) => row.platform === 'web')
  const downloads = table(src('downloads.csv')).filter((row) => row.file === 'mp4-h264-aac.mp4')
  for (const { sdk, sdk_bytes } of runs) {
    const file = downloads.find((row) => row.player === sdk)
    assert.equal(file?.code, sdk_bytes, sdk)
  }
})

test('files that need the same code share a bar, and the unit is what crosses the network', () => {
  const groups = downloadGroups(
    parseRuns(
      [
        'file,container,video,audio,player,code,gzip,parts',
        'a,MP4,H.264,AAC,Other,900000,250000,other.js',
        'c,AVI,MPEG-4,MP3,XVP,9000000,2500000,core.wasm index.js more.wasm',
        'a,MP4,H.264,AAC,XVP,3000000,1000000,core.wasm index.js',
        'b,MOV,H.264,AAC,XVP,3000000,1000000,core.wasm index.js',
        'b,MOV,H.264,AAC,Other,900000,250000,other.js',
        'c,AVI,MPEG-4,MP3,Other,900000,250000,other.js',
      ].join('\n'),
    ),
  )
  assert.deepEqual(
    groups.map(({ player, files: list, gzip }) => [player, list.length, gzip]),
    [
      ['XVP', 2, 1000000],
      ['XVP', 1, 2500000],
      ['Other', 3, 250000],
    ],
  )
  // The page counts the recorded files in the same way.
  const rows = table(src('downloads.csv'))
  const chart = real.split('id="downloads-title"')[1].split('</ol>')[0]
  const bars = parts(
    chart,
    /class="name">([^<]+)(?:<small>(\d+) files?<\/small>)?<[^]*?class="value">([^<]+)</g,
  )
  const sizes = new Set(rows.filter((row) => Number(row.gzip)).map((row) => row.player + row.gzip))
  assert.equal(bars.length, sizes.size)
  const ours = bars.filter(([name]) => name.startsWith('XVP'))
  assert.equal(
    ours.reduce((sum, [, count]) => sum + Number(count), 0),
    rows.filter((row) => row.player === 'XVP').length,
  )
  for (const [name, , size] of bars) {
    const own = rows.filter((row) => row.player === (name.startsWith('XVP') ? 'XVP' : name))
    assert.ok(
      own.some((row) => (Number(row.gzip) / 1e6).toFixed(2) + ' MB' === size),
      name + size,
    )
  }
})
