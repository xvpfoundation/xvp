// What all comparisons on the site share: how they read the recorded runs.
import { existsSync, readFileSync } from 'node:fs'

/** A table of runs in `src`, or nothing if nobody has recorded it yet. */
export function readTable(name) {
  const file = new URL('./src/' + name, import.meta.url)
  return existsSync(file) ? readFileSync(file, 'utf8') : undefined
}
export const readRuns = (name) => {
  const text = readTable(name)
  return text && parseRuns(text)
}

/** The rows of a table by the names in its first line. */
export function parseRuns(text) {
  const [head, ...lines] = text.trim().split('\n')
  const names = head.split(',')
  return lines.map((line) => {
    const cells = line.split(',')
    return Object.fromEntries(names.map((name, i) => [name, cells[i]]))
  })
}

export const times = (ratio) => ratio.toFixed(1) + '×'
