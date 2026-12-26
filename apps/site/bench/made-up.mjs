// Writes made-up results of lab/compare/compare.mjs, to see and test the benchmark page
// before there are real ones. The numbers mean nothing. The page says so, and a build
// for visitors refuses them.
//
//   node bench/made-up.mjs .cache/made-up.csv
//   NETWORK_RESULTS=.cache/made-up.csv node build.mjs
import { writeFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'
import { PLAYERS } from '../../../lab/compare/plan.mjs'
import { CONDITIONS } from '../../../lab/compare/trouble.mjs'

const COLUMNS =
  'format,condition,round,player,first,open,waiting,seen,finished,height,wrong,code,gzip,requests,at,took,busy,tries,error'

/** The text of both files. XVP wins, ties and loses, so that each can be seen. */
export function madeUp(rounds = 12) {
  let state = 7
  const random = () => (state = (state * 48271) % 2147483647) / 2147483647
  const about = (value, spread) => Math.round(value * (1 - spread / 2 + spread * random()))
  const lines = [COLUMNS]
  for (const [f, format] of Object.keys(PLAYERS).entries())
    for (const [c, condition] of Object.keys(CONDITIONS).entries())
      for (let round = 1; round <= rounds; round++)
        for (const [p, player] of PLAYERS[format].entries()) {
          const kind = (p + c + f) % 5
          const never = kind === 4 && c === 10
          const stuck = !never && kind === 3 && (c > 6 || random() < 0.2)
          const seen = never ? 0 : stuck ? about(500, 0.8) : kind === 2 ? about(950, 0.1) : 1000
          const cells = [
            format,
            condition,
            round,
            player,
            ...(never ? ['', ''] : [about(700 + 350 * kind, 0.3), about(400 + 200 * kind, 0.3)]),
            never ? 100_000 : stuck ? about(60_000, 0.4) : about(1500 * kind * (c % 3), 0.6),
            Math.min(1000, seen),
            Number(!never && !stuck),
            never ? 0 : about(300 + 100 * (4 - kind), 0.2),
            0,
            1_000_000 + 100_000 * p,
            300_000 + 10_000 * p,
            50,
            '2000-01-01T00:00:00Z',
            50,
            0.2,
            1,
            never || stuck ? 'Made up' : '',
          ]
          lines.push(cells.join())
        }
  const players = [...new Set(Object.values(PLAYERS).flat())]
  return {
    csv: lines.join('\n') + '\n',
    about: {
      madeUp: true,
      rounds,
      jobs: 3,
      seed: '1',
      browser: 'Browser 0',
      machine: { processor: 'imaginary computer', memory: '0 GB', system: 'no system' },
      players: Object.fromEntries(players.map((name) => [name, { version: '0.0.0' }])),
      began: '2000-01-01T00:00:00Z',
      ended: '2000-01-01T09:00:00Z',
      repeated: [],
    },
  }
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const { csv, about } = madeUp()
  writeFileSync(process.argv[2], csv)
  writeFileSync(process.argv[2].replace(/\.csv$/, '.json'), JSON.stringify(about, null, 2) + '\n')
}
