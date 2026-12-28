// Counts the features in features.json, for the whole site, for each platform and for
// each area. Each cell is a status, or
// { claim } for a status that was carried over from older notes and not
// confirmed against the code.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { platforms as screens } from './platforms.mjs'

const data = JSON.parse(readFileSync(new URL('features.json', import.meta.url), 'utf8'))
// The stored columns keep their original order when the site changes its navigation.
const platforms = screens.filter(({ sdk }) => sdk).map(({ name }) => name)
const columns = platforms.map((name) => data.platforms.indexOf(name) + 1)
assert.deepEqual(platforms.toSorted(), data.platforms.toSorted())
const sections = data.sections.map((section) => ({
  ...section,
  rows: section.rows.map((row) => [row[0], ...columns.map((at) => row[at])]),
}))
export const featureTable = { platforms, sections }
export const checked = new Date(data.checked + 'T00:00:00Z').toLocaleDateString('en-US', {
  day: 'numeric',
  month: 'long',
  year: 'numeric',
  timeZone: 'UTC',
})

const state = (status) =>
  typeof status !== 'string'
    ? 'unchecked'
    : status === 'Yes'
      ? 'yes'
      : status === 'Planned'
        ? 'planned'
        : 'some'

const rows = sections.flatMap((section) => section.rows)
export const featureCount = rows.length

const tally = (list, column) => {
  const count = (kind) => list.filter((row) => state(row[column + 1]) === kind).length
  return {
    full: count('yes'),
    some: count('some'),
    planned: count('planned'),
    unchecked: count('unchecked'),
  }
}
// Per platform: how many features are fully supported, have limits and are still to come.
export const coverage = platforms.map((name, column) => ({ name, ...tally(rows, column) }))
// The same counts for one platform, split by feature area.
export const areas = (name) =>
  sections.map(({ id, title, rows: list }) => ({
    id,
    title,
    total: list.length,
    ...tally(list, platforms.indexOf(name)),
  }))

/** How many features at least one platform still waits for. */
export const roadmapCount = rows.filter((row) =>
  platforms.some((_, column) => state(row[column + 1]) === 'planned'),
).length
