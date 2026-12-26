import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'

const cli = fileURLToPath(new URL('registry-report.mjs', import.meta.url))
const missing = (name) => ({ enabled: 1, observed: 0, missing: [name], evidence: {} })

function report(browser) {
  const installed = browser === 'safari'
  const entry = (name, row) => ({
    enabled: 1,
    observed: 1,
    missing: [],
    evidence: { [name]: { browser, ...row } },
  })
  return {
    key: '0123456789abcdef',
    build: 'abcd1234abcd',
    sdk: { 'index.js': 'a'.repeat(64), 'assets/ffmpeg.wasm': 'b'.repeat(64) },
    target: { browser, version: installed ? '27.3' : '159.0', installed },
    decoders: entry('h264', { id: 'mp4-h264-aac' }),
    demuxers: entry('mov', { file: 'sample.mov', sha256: 'c'.repeat(64) }),
    failures: [],
  }
}

function render(t, ...reports) {
  const cwd = mkdtempSync(join(tmpdir(), 'xvp-registry-report-'))
  t.after(() => rmSync(cwd, { recursive: true, force: true }))
  const paths = reports.map((data, i) => {
    const path = join(cwd, i + '.json')
    writeFileSync(path, JSON.stringify(data))
    return path
  })
  return spawnSync(process.execPath, [cli, ...paths], { cwd, encoding: 'utf8' })
}

test('portable report escapes fixtures and preserves missing evidence per browser', (t) => {
  const safari = report('safari')
  const chrome = report('chrome')
  safari.decoders.evidence.h264.id = 'lab</span><script>alert(1)</script>'
  chrome.demuxers.evidence.mov.file = 'clip<img src=x onerror=alert(2)>&.mov'
  chrome.decoders = missing('h264')
  chrome.failures.push({ browser: 'chrome', id: 'bad<clip>', reason: 'failed <check> & retry' })

  const { status, stdout, stderr } = render(t, safari, chrome)
  assert.equal(status, 0, stderr)
  assert.match(stdout, /<!doctype html>/i)
  assert.match(stdout, /Safari 27\.3/)
  assert.match(stdout, /Chrome 159\.0/)
  assert.match(stdout, /1\/1 decoders/)
  assert.match(stdout, /0\/1 decoders/)
  assert.match(stdout, /Unobserved/)
  assert.match(stdout, /lab&lt;\/span&gt;&lt;script&gt;alert\(1\)&lt;\/script&gt;/)
  assert.match(stdout, /clip&lt;img src=x onerror=alert\(2\)&gt;&amp;\.mov/)
  assert.match(stdout, /bad&lt;clip&gt;.*failed &lt;check&gt; &amp; retry/)
  assert.doesNotMatch(stdout, /<script>alert|<img src=x|<clip>|<check>/)
})

const otherSDK = { ...report('chrome').sdk, 'assets/ffmpeg.wasm': 'd'.repeat(64) }
for (const [field, change, reason] of [
  ['catalogue', { key: 'fedcba9876543210' }, /Different catalogue/],
  ['build', { build: 'abcd1234abce' }, /Different build/],
  ['SDK', { sdk: otherSDK }, /Different SDK/],
  ['decoders', { decoders: missing('hevc') }, /Different registry/],
  ['demuxers', { demuxers: missing('avi') }, /Different registry/],
]) {
  test('refuses reports with different ' + field, (t) => {
    const { status, stdout, stderr } = render(t, report('safari'), {
      ...report('chrome'),
      ...change,
    })
    assert.notEqual(status, 0)
    assert.match(stderr, reason)
    assert.equal(stdout, '')
  })
}
