// Which sessions a round has, in which order, and how long the rest will take.
import { CONDITIONS, chance } from './trouble.mjs'

export const PLAYERS = {
  hls: ['XVP', 'hls.js', 'Shaka Player', 'Video.js'],
  dash: ['XVP', 'dash.js', 'Shaka Player', 'Video.js'],
}
/** What tells one session from another. */
export const name = ({ format, condition, round, player }) =>
  [format, condition, round, player].join()

/** All sessions of a round in an order that follows from the seed and the round. */
export function planRound(round, { seed, formats, conditions, players }) {
  const all = []
  for (const format of formats ?? Object.keys(PLAYERS))
    for (const condition of conditions ?? Object.keys(CONDITIONS))
      for (const player of PLAYERS[format])
        if (!players || players.includes(player)) all.push({ format, condition, round, player })
  const place = new Map(all.map((one) => [one, chance(seed, 'order', name(one))]))
  return all.sort((a, b) => place.get(a) - place.get(b))
}

/** Seconds until the sessions in `left` are done, `jobs` at once. `past` holds sessions
 * with the seconds that they `took`. */
export function timeLeft(left, past, jobs) {
  if (!past.length) return undefined
  const mean = (list) => list.reduce((sum, { took }) => sum + took, 0) / list.length
  const kind = ({ format, condition, player }) => [format, condition, player].join()
  const known = Map.groupBy(past, kind)
  const usual = mean(past)
  const each = left.map((one) => (known.has(kind(one)) ? mean(known.get(kind(one))) : usual))
  return each.reduce((sum, seconds) => sum + seconds, 0) / jobs
}

export function duration(seconds) {
  const minutes = Math.round(seconds / 60)
  return minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`
}
