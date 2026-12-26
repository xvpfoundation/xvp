import assert from 'node:assert/strict'
import { readFileSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { after, test } from 'node:test'
import { serve } from '../shared/server.mjs'
import { matrix } from '../shared/codec-matrix.mjs'

const reportsDir = mkdtempSync(join(tmpdir(), 'xvp-reports-'))
const { base, server, key, build, cases } = await serve(0, { reportsDir })
after(() => {
  server.close()
  server.closeAllConnections()
  rmSync(reportsDir, { recursive: true, force: true })
})
test('the deployed player links the XVP license, complete icon notices and the Rust graph', async () => {
  const page = await fetch(base + '/codec-notice.html')
  assert.equal(page.status, 200)
  assert.match(await page.text(), /href="\/THIRD-PARTY-NOTICES.txt"/)
  const res = await fetch(base + '/THIRD-PARTY-NOTICES.txt')
  assert.equal(res.status, 200)
  assert.match(res.headers.get('content-type'), /^text\/plain/)
  const text = await res.text()
  const version = JSON.parse(readFileSync('package-lock.json')).packages['node_modules/lucide']
    .version
  const license = readFileSync('LICENSE', 'utf8')
  const icons = readFileSync('node_modules/lucide/LICENSE', 'utf8')
  assert.ok(text.startsWith(`${license}\n\nlucide ${version}\n\n${icons}\n\n`))
  assert.match(text, /^wasm-bindgen [0-9.]+ /m)
  assert.match(text, /^roxmltree [0-9.]+ /m)
})

const prefix = join(reportsDir, key + '-' + build)
const report = (browser, extra = {}) => ({
  key,
  build,
  browser,
  version: '1.0',
  mode: 'full',
  jobs: 1,
  repeat: 1,
  total: cases.length,
  results: cases.map(({ id }) => ({ id, iteration: 1, status: 'pass' })),
  finished: new Date().toISOString(),
  ...extra,
})
const save = (suffix, data) => writeFileSync(prefix + suffix + '.json', JSON.stringify(data))
const get = async (source) => {
  const res = await fetch(base + '/report.json' + (source ? '?source=' + source : ''))
  assert.equal(res.status, 200)
  return res.json()
}

test('default Chrome and named CLI reports follow independent full runs', async () => {
  assert.equal(await get(), null)
  const chrome = report('chrome')
  const chromium = report('chromium')
  const firefox = report('firefox')
  const webkit = report('webkit')
  save('', chrome)
  save('-full-chromium', chromium)
  save('-full-firefox', { ...firefox, finished: undefined, results: firefox.results.slice(0, 1) })
  save('-full-webkit', webkit)
  assert.deepEqual(await get(), chrome)
  assert.deepEqual(await get('chrome'), chrome)
  assert.deepEqual(await get('chromium'), chromium)
  assert.deepEqual(await get('webkit'), webkit)
  assert.equal((await get('firefox')).results.length, 1)
  save('-full-firefox', firefox)
  assert.deepEqual(await get('firefox'), firefox)
})

test('installed reports use the latest full run per browser, ignoring unrelated files', async () => {
  const safari = report('safari', { installed: true })
  const firefox = report('firefox', { installed: true })
  const chrome = report('chrome', { installed: true })
  save('-installed-1700000000000', chrome)
  save('-installed-1700000000002', safari)
  save('-installed-1700000000001', { ...safari, version: '0.9' })
  save('-installed-1700000000003', firefox)
  save('-installed-1700000000004', { ...safari, mode: 'selection' })
  save('-installed-1700000000005', { ...safari, software: true })
  save('-installed-1700000000006', { ...safari, key: 'other' })
  save('-installed-1700000000007', { ...safari, build: 'other' })
  save('-installed-1700000000008', { ...safari, results: safari.results.slice(1) })
  save('-installed-1700000000009', {
    ...safari,
    results: safari.results.with(0, safari.results[1]),
  })
  save('-installed-1700000000010', { ...safari, installed: false })
  save('-other-installed-1700000000011', { ...safari, version: '2' })
  writeFileSync(prefix + '-installed-1700000000012.json', '{')
  if (process.platform !== 'win32')
    symlinkSync(prefix + '-installed-1700000000001.json', prefix + '-installed-1700000000013.json')
  assert.deepEqual(await get('installed-safari'), safari)
  assert.deepEqual(await get('installed-firefox'), firefox)
  assert.deepEqual(await get('installed-chrome'), chrome)
  save('-installed-1700000000014', {
    ...safari,
    finished: undefined,
    results: safari.results.slice(0, 2),
  })
  assert.equal((await get('installed-safari')).results.length, 2)
})

test('software matrices accept only their own IDs, mode and runner and cannot replace full reports', async () => {
  const catalogue = await (await fetch(base + '/api/cases')).json()
  assert.deepEqual(catalogue.matrix, matrix)
  for (const id of matrix)
    assert.ok(
      cases.some((c) => c.id === id && c.protocol === 'file'),
      id,
    )
  const selection = report('safari', {
    installed: true,
    mode: 'selection',
    software: true,
    total: matrix.length,
    results: matrix.map((id) => ({ id, iteration: 1, status: 'pass' })),
  })
  const full = await get('installed-safari')
  save('-installed-1710000000000', selection)
  save('-installed-1710000000001', { ...selection, software: false })
  save('-installed-1710000000002', {
    ...selection,
    results: selection.results.with(0, { id: 'uhd', iteration: 1 }),
  })
  assert.deepEqual(await get('matrix-installed-safari'), selection)
  assert.deepEqual(await get('installed-safari'), full)
  const cli = { ...selection, browser: 'chrome', installed: false }
  save('-selection-chrome-wasm', cli)
  assert.equal(await get('matrix-chrome'), null)
  save('-selection-matrix-chrome-wasm', cli)
  assert.deepEqual(await get('matrix-chrome'), cli)
  assert.equal(await get('matrix-installed-chrome'), null)
  assert.equal(await get('matrix-firefox'), null)
})

test('source parameters cannot select paths, unknown sources or ambiguous reports', async () => {
  for (const source of [
    '',
    '..%2Fpackage.json',
    'constructor',
    'chrome&source=firefox',
    'firefox-wasm',
  ]) {
    assert.equal((await fetch(base + '/report.json?source=' + source)).status, 400)
  }
})
