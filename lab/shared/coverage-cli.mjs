// Shows which cases of the catalogue the given reports of one build have covered.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { parseArgs } from 'node:util'
import { coverage } from './coverage.mjs'

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: { json: { type: 'boolean' }, strict: { type: 'boolean' } },
})
const read = (file) => JSON.parse(readFileSync(file, 'utf8'))
const reports = positionals.map(read)
if (!reports.length) throw Error('Supply completed lab report JSON paths from a single build')
const { key } = reports[0]
assert.match(key, /^[a-f0-9]{16}$/)
const { evidence, ...summary } = coverage(read('.lab/' + key + '/index.json'), reports)
if (values.json) console.log(JSON.stringify({ ...summary, evidence }, null, 2))
else console.log(summary)
if (values.strict && (summary.missing.length || !summary.observed)) process.exitCode = 1
