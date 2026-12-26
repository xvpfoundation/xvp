import { readFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'

const finite = (n) => Number.isFinite(n) && n >= 0
function median(values) {
  const sorted = [...values].sort((a, b) => a - b)
  return sorted[Math.floor(sorted.length / 2)]
}

// Median bounds, not a point estimate. Each capture takes time to acquire
// and a first positive screenshot can be later than first presentation.
export function startupReport(log, rounds = 5) {
  if (!Number.isSafeInteger(rounds) || rounds < 1 || rounds % 2 !== 1)
    throw Error('Expected an odd number of rounds')
  if (!log.includes('** TEST SUCCEEDED **') || /\*\* TEST FAILED \*\*|: error:/.test(log))
    throw Error('Incomplete or failed UI run')
  const rows = new Map()
  for (const line of log.split('\n')) {
    if (!line.includes('XVP FIRST')) continue
    const match =
      /XVP FIRST path=(plain|reader|native) load=(true|false) lowerMs=(\S+) upperMs=(\S+) samples=(\d+) cores=(\S+)\s*$/.exec(
        line,
      )
    if (!match) throw Error('Invalid marker observation')
    const [, path, load, ...numbers] = match
    const [lower, upper, samples, cores] = numbers.map(Number)
    if (
      ![lower, upper, cores].every(finite) ||
      upper <= lower ||
      upper >= 3000 ||
      !Number.isSafeInteger(samples) ||
      samples < 1 ||
      (load === 'true' && cores <= 1)
    )
      throw Error('Invalid timing or CPU observation')
    const key = path + (load === 'true' ? ' loaded' : ' idle')
    if (!rows.has(key)) rows.set(key, [])
    rows.get(key).push({ lower, upper, cores })
  }
  if (rows.size !== 6) throw Error('Missing comparison arm')
  return Array.from(rows, ([route, samples]) => {
    if (samples.length !== rounds) throw Error('Wrong sample count for ' + route)
    const upper = samples.map((s) => s.upper)
    const cores = samples.map((s) => s.cores)
    return {
      route,
      n: rounds,
      medianLowerMs: median(samples.map((s) => s.lower)),
      medianUpperMs: median(upper),
      worstUpperMs: Math.max(...upper),
      minCores: Math.min(...cores),
      maxCores: Math.max(...cores),
    }
  })
}
if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  console.table(startupReport(readFileSync(process.argv[2], 'utf8')))
}
