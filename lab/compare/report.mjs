// Turn the sessions of compare.mjs into medians, intervals and verdicts. The rules
// are in METHOD.md under "Statistics". The benchmark page of the site uses the same code.
//
//   node lab/compare/report.mjs network.csv
import { readFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'

/** What is compared, which way is better, and the smallest difference that a viewer
 * could notice: a number, or a share of the other player's value. */
export const MEASURES = {
  first: { better: -1, least: 100 },
  open: { better: -1, least: 100 },
  waiting: { better: -1, least: 250 },
  seen: { better: 1, least: 10 },
  finished: { better: 1, least: 0.5 },
  height: { better: 1, share: 0.1 },
}
export const OURS = 'XVP'
/** How often a verdict may be wrong by chance. */
const RISK = 0.05
const NUMBERS = 'first,open,waiting,seen,finished,height,wrong,round,code,gzip,busy,took,tries'

export function parse(text) {
  const [head, ...lines] = text.trim().split('\n')
  const names = head.split(',')
  const rows = lines.map((line) => {
    const cells = line.split(',')
    const row = Object.fromEntries(names.map((name, i) => [name, cells[i]]))
    for (const name of NUMBERS.split(',')) if (name in row) row[name] = Number(row[name])
    // Without a picture the first one never came. Left out, a failure would look good.
    if (!row.seen) row.first = row.open = Infinity
    return row
  })
  // Every player has to have the same rounds, or the pairs are not fair.
  const rounds = new Set(rows.map(({ round }) => round))
  const kind = ({ format, condition, player }) => [format, condition, player].join(' ')
  for (const [name, own] of Map.groupBy(rows, kind))
    if (own.length !== rounds.size || new Set(own.map(({ round }) => round)).size !== rounds.size)
      throw Error(`${name} does not have each of the ${rounds.size} rounds once`)
  return rows
}

export function median(values) {
  const sorted = values.toSorted((a, b) => a - b)
  const middle = sorted.length >> 1
  if (sorted.length % 2) return sorted[middle]
  const [low, high] = [sorted[middle - 1], sorted[middle]]
  // Between "infinitely better" and "infinitely worse" lies no difference.
  return low === -high ? 0 : (low + high) / 2
}

/** The chance that at most `k` of `n` fair coins show heads. */
export function atMost(k, n) {
  let [term, sum] = [2 ** -n, 0]
  for (let i = 0; i <= k; i++) {
    sum += term
    term *= (n - i) / (i + 1)
  }
  return sum
}

/** An interval that holds the true median in at least 95% of all repetitions, for any
 * distribution: from the k-th smallest to the k-th largest value, with the largest k
 * that the binomial distribution allows. Undefined for fewer than six values. */
export function interval(values) {
  const sorted = values.toSorted((a, b) => a - b)
  const n = sorted.length
  let k = 0
  while (2 * atMost(k, n) <= RISK) k++
  return k ? [sorted[k - 1], sorted[n - k]] : undefined
}

/** The chance that luck alone gives differences as one-sided as these, by the sign test.
 * Two equal values count against a difference. */
export function luck(differences) {
  const n = differences.length
  const one = Math.max(...[1, -1].map((way) => differences.filter((d) => d * way > 0).length))
  return Math.min(1, 2 * atMost(n - one, n))
}

/** Compare two players in the rounds that both took part in. Both are lists of a round
 * and its value, and `rule` is like the ones in MEASURES. */
export function compare({ least, share }, ours, theirs) {
  const others = new Map(theirs)
  // Two that never come are alike.
  const differences = ours
    .filter(([round]) => others.has(round))
    .map(([round, own]) => (own === others.get(round) ? 0 : own - others.get(round)))
  const difference = median(differences)
  const needed = least ?? share * median([...others.values()])
  const range = interval(differences)
  const small = (value) => Math.abs(value) < needed
  return {
    difference,
    interval: range,
    chance: luck(differences),
    noticeable: difference !== 0 && !small(difference),
    // Not only no proof of a difference, but proof that there is none to notice.
    alike: Boolean(range?.every(small)),
  }
}

/** The largest chance that still counts as sure when this many comparisons are made at
 * once. By the procedure of Benjamini and Hochberg, at most one in twenty of the
 * comparisons that pass is expected to be luck. */
export function limit(chances) {
  const sorted = chances.toSorted((a, b) => a - b)
  return sorted.findLast((chance, i) => chance <= (RISK * (i + 1)) / sorted.length) ?? 0
}

/** Say for each comparison whether XVP is better, worse or neither. All that a reader
 * sees together have to be judged together. `list` holds pairs of a rule and a comparison. */
export function judge(list) {
  const sure = limit(list.map(([, { chance }]) => chance))
  for (const [{ better }, comparison] of list) {
    const { difference, chance, noticeable } = comparison
    comparison.sure = Boolean(comparison.interval) && chance <= sure
    const real = comparison.sure && noticeable
    comparison.verdict = !real ? 'tie' : Math.sign(difference) === better ? 'better' : 'worse'
  }
}

export function report(rows) {
  const groups = Map.groupBy(rows, ({ format, condition }) => `${format} ${condition}`)
  const results = [...groups.values()].map((group) => {
    const { format, condition } = group[0]
    const players = Map.groupBy(group, ({ player }) => player)
    const ours = players.get(OURS) ?? []
    return {
      format,
      condition,
      players: [...players].map(([player, sessions]) => ({
        player,
        sessions: sessions.length,
        finished: sessions.filter(({ finished }) => finished).length,
        code: median(sessions.map(({ code }) => code)),
        gzip: median(sessions.map(({ gzip }) => gzip)),
        wrong: sessions.reduce((sum, { wrong }) => sum + wrong, 0),
        measures: Object.fromEntries(
          Object.entries(MEASURES).map(([name, rule]) => {
            const values = (own) => own.map((row) => [row.round, row[name]])
            const all = sessions.map((row) => row[name])
            const against =
              player !== OURS && ours.length
                ? compare(rule, values(ours), values(sessions))
                : undefined
            return [name, { median: median(all), interval: interval(all), ours: against }]
          }),
        ),
      })),
    }
  })
  judge(
    results.flatMap(({ players }) =>
      players.flatMap(({ measures }) =>
        Object.entries(measures).flatMap(([name, { ours }]) =>
          ours ? [[MEASURES[name], ours]] : [],
        ),
      ),
    ),
  )
  return results
}

/** How many comparisons XVP won, tied and lost. */
export function tally(results) {
  const verdicts = { better: 0, tie: 0, worse: 0 }
  for (const { players } of results)
    for (const { measures } of players)
      for (const { ours } of Object.values(measures)) if (ours) verdicts[ours.verdict]++
  return verdicts
}

function print(results) {
  const show = (value) =>
    Math.abs(value) === Infinity ? 'never' : String(Math.round(value * 100) / 100)
  for (const { format, condition, players } of results) {
    console.log(`\n${format.toUpperCase()} ${condition}`)
    for (const { player, sessions, finished, measures } of players) {
      const cells = Object.entries(measures)
        .filter(([name]) => name !== 'finished')
        .map(([name, { median: middle, interval: range, ours }]) => {
          const mark = { better: ' <', worse: ' >', tie: ' =' }[ours?.verdict] ?? ''
          return `${name} ${show(middle)} [${range?.map(show).join(' ') ?? '–'}]${mark}`
        })
      console.log(`  ${player.padEnd(13)} ${finished}/${sessions}  ${cells.join('  ')}`)
    }
  }
  console.log('\nXVP against each other player:', tally(results), '(< XVP is better, > worse)')
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href)
  print(report(parse(readFileSync(process.argv[2], 'utf8'))))
