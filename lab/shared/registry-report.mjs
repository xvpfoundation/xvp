// Render already-audited registry results. Never union coverage across targets.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'

const reports = process.argv.slice(2).map((path) => JSON.parse(readFileSync(path, 'utf8')))
const [first] = reports
assert.ok(first, 'Supply one or more registry.mjs --browser NAME --json reports')
assert.match(first.key, /^[a-f0-9]{16}$/)
assert.match(first.build, /^[a-f0-9]{12}$/)
assert.ok(first.sdk && Object.keys(first.sdk).length)
const groups = ['decoders', 'demuxers']
const labels = new Set()
function inventory({ evidence, enabled, observed, missing }) {
  const keys = Object.keys(evidence)
  const names = [...keys, ...missing]
  assert.equal(keys.length, observed, 'Inconsistent evidence count')
  assert.equal(names.length, enabled, 'Incomplete inventory')
  assert.equal(new Set(names).size, enabled, 'Duplicate registry entry')
  return names.sort()
}
for (const report of reports) {
  assert.equal(report.key, first.key, 'Different catalogue')
  assert.equal(report.build, first.build, 'Different build')
  assert.deepEqual(report.sdk, first.sdk, 'Different SDK')
  const target = report.target
  assert.ok(target?.browser && target.version, 'Audit each browser separately with --browser')
  const label = [target.browser, target.version, target.installed].join('/')
  assert.ok(!labels.has(label), 'Duplicate browser and runner')
  labels.add(label)
  for (const group of groups) {
    assert.deepEqual(inventory(report[group]), inventory(first[group]), 'Different registry')
    for (const row of Object.values(report[group].evidence)) {
      assert.equal(row.browser, target.browser, 'Different evidence browser')
      assert.ok(row.file || row.id, 'Missing fixture')
    }
  }
}

// All report fields go into text nodes. No report data is interpolated into
// scripts, links, CSS or attributes. Replace tokens only once.
const escape = (text) =>
  String(text).replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;')
const browser = ({ target }) =>
  escape(target.browser[0].toUpperCase() + target.browser.slice(1) + ' ' + target.version)
const columns = reports.map((report) => {
  const counts = groups.map((group) => {
    const { observed, enabled } = report[group]
    return observed + '/' + enabled + ' ' + group
  })
  return `<th scope="col">${browser(report)}
    <small>${report.target.installed ? 'Installed' : 'Automated'} · ${counts.join(' · ')}</small></th>`
})
const rows = []
for (const group of groups) {
  for (const name of inventory(first[group])) {
    let missing = false
    const cells = reports.map((report) => {
      const row = Object.hasOwn(report[group].evidence, name) && report[group].evidence[name]
      if (!row) missing = true
      const value = row
        ? `<span>${escape(row.file ?? row.id)}</span><small>${row.file ? 'Reference' : 'Lab'}</small>`
        : '<strong>Unobserved</strong>'
      return `<td><b>${browser(report)}</b>${value}</td>`
    })
    rows.push(
      `<tr data-group="${group}" data-missing="${missing}"><th scope="row">${escape(name)}<small>${group.slice(0, -1)}</small></th>${cells.join('')}</tr>`,
    )
  }
}

const failures = reports.flatMap((report) =>
  report.failures.map(
    (item) =>
      `<li>${browser(report)} · ${escape(item.file ?? item.id)} — ${escape(item.reason)}</li>`,
  ),
)
const fields = {
  build: first.build,
  catalogue: first.key,
  columns: columns.join(''),
  rows: rows.join('\n'),
  failures: failures.length
    ? `<details open><summary>Failed checks (${failures.length})</summary><ul>${failures.join('')}</ul></details>`
    : '',
}
const template = readFileSync(new URL('./registry-report.html', import.meta.url), 'utf8')
process.stdout.write(template.replace(/<!-- (\w+) -->/g, (_, field) => fields[field]))
