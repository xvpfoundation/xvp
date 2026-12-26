// Streaming under trouble, from src/network.csv and src/network.json. The program
// lab/compare/compare.mjs writes both, and lab/compare/METHOD.md says how. While they
// are missing, the page has no such section.
import { existsSync, readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { OURS, parse, report } from '../../lab/compare/report.mjs'

const counts = ({ trial, madeUp }) => !trial && !madeUp
const recorded = fileURLToPath(new URL('./src/network.csv', import.meta.url))
/** The results in `src`, or those that NETWORK_RESULTS names for a preview. Undefined if
 * there are none. */
export function readNetwork(preview = process.env.NETWORK_RESULTS, file = recorded) {
  if (preview) file = resolve(preview)
  if (!existsSync(file)) return undefined
  const about = JSON.parse(readFileSync(file.replace(/\.csv$/, '.json'), 'utf8'))
  const reason = !counts(about)
    ? 'holds results that do not count. Measure again without --trial'
    : !about.ended
      ? 'is not complete. Run compare.mjs to its end'
      : about.rounds < 10 && 'has fewer than 10 rounds'
  if (reason && !preview) throw Error(`${file} ${reason}`)
  return { file, about, results: report(parse(readFileSync(file, 'utf8'))) }
}

const best = ({ players }, id, better) =>
  players
    .filter(({ player }) => player !== OURS)
    .toSorted((a, b) => (b.measures[id].median - a.measures[id].median) * better)[0]
/** Whether more (1) or less (-1) is better, for each question. */
const better = { waiting: -1, first: -1, finished: 1, seen: 1, height: 1 }

/** In how many conditions XVP is ahead of, level with and behind the best other player. */
function standing(results, format, id) {
  const count = { better: 0, tie: 0, worse: 0 }
  for (const result of results.filter((one) => one.format === format))
    count[best(result, id, better[id]).measures[id].ours.verdict]++
  return count
}

/** The same for each question about one format. */
export const networkStandings = ({ results }, format) =>
  Object.fromEntries(Object.keys(better).map((id) => [id, standing(results, format, id)]))
