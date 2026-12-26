// Audit one Swift Testing run against a saved /api/cases response. The web
// build field in that response says nothing about the tested Apple binary.
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'
import { parseArgs, stripVTControlCharacters } from 'node:util'

const hosts = new Set(['ios-simulator', 'ios-device', 'macos', 'tvos-simulator', 'tvos-device'])
const controls = new Map([
  ['frozen-picture', 'freeze'],
  ['muted-track', 'mute'],
  ['truncated', 'reject'],
  ['garbage', 'reject'],
  ['missing', 'reject'],
  ['oversize', 'reject'],
])
const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex')

function samples(item, text, forced, strict) {
  const { expect, stamped } = item
  const fields = text.split(', ')
  const evidence = {}
  if (item.video !== 'none') {
    const video = /^(CPU|VideoToolbox|VideoToolbox\+CPU) video span ([0-9.e+-]+)$/.exec(
      fields.shift(),
    )
    const stamps = /^stamps (\d+)\.\.\.(\d+)$/.exec(fields.shift())
    assert.ok(video && stamps, 'Missing video samples')
    const decoder = video[1]
    const span = Number(video[2])
    assert.ok(Number.isFinite(span) && span >= 0.5, 'Insufficient video progress')
    assert.ok(!forced || decoder === 'CPU', 'Unexpected VideoToolbox decoder')
    evidence.video = { decoder, span }
    // The Swift test checks changing pixels on unmarked streams. The five
    // sampled cells on those streams contain no interpretable timecode.
    if (stamped) {
      const first = Number(stamps[1])
      const max = Number(stamps[2])
      assert.ok(
        max <= 31 && (expect === 'freeze' ? first === 0 && max === 0 : max > first),
        'Wrong picture timecode',
      )
      Object.assign(evidence.video, { first, max })
    }
  }
  if (item.audio !== 'none') {
    const audio = /^audio span ([0-9.e+-]+), PCM ([0-9.e+-]+)s, peak (\d+)$/.exec(
      fields.splice(0, 3).join(', '),
    )
    assert.ok(audio, 'Missing audio samples')
    const [span, seconds, peak] = audio.slice(1).map(Number)
    assert.ok(
      [span, seconds].every(Number.isFinite) && span >= 0.2 && seconds >= 0.25,
      'Insufficient PCM',
    )
    assert.ok(peak <= 32768 && (expect === 'mute' ? peak <= 32 : peak > 32), 'Wrong PCM peak')
    evidence.audio = { span, seconds, peak }
  }
  if (stamped && item.video !== 'none' && item.duration >= 4) {
    const match = /^seek stamp (\d+)$/.exec(fields.shift())
    const stamp = Number(match?.[1])
    assert.ok(
      expect === 'freeze' ? stamp === 0 : stamp >= 12 && stamp <= 14,
      'Missing or incorrect seek stamp',
    )
    if (strict && item.id === 'one-fps') assert.equal(stamp, 12, 'Wrong one-fps covering frame')
    evidence.seekStamp = stamp
    if (strict || fields.length) {
      const resumed = /^resumed video ([0-9.e+-]+) audio ([0-9.e+-]+)$/.exec(fields.shift())
      assert.ok(resumed, 'Missing resumed samples')
      const [video, audio] = resumed.slice(1).map(Number)
      const silentTail = item.audio === 'none' || item.id === 'audio-ends-first'
      assert.ok(
        Number.isFinite(video) && video >= (item.id === 'one-fps' ? 0.9 : 0.15),
        'Insufficient resumed video',
      )
      assert.ok(
        Number.isFinite(audio) && (silentTail ? audio === 0 : audio >= 0.1),
        'Unexpected resumed PCM',
      )
      evidence.resumed = { video, audio }
    }
  } else if (item.video === 'none' && item.duration >= 4 && (strict || fields.length)) {
    const seek = /^audio seek ([0-9.e+-]+)$/.exec(fields.shift())
    const span = Number(seek?.[1])
    assert.ok(Number.isFinite(span) && span >= 0.1, 'Insufficient audio seek progress')
    evidence.audioSeek = span
  }
  assert.ok(!fields.length, 'Unexpected sample fields')
  return evidence
}

function result(item, rows, { forced, hasHeader, strict }) {
  const { expect, id } = item
  const control = expect === 'freeze' || expect === 'mute'
  if (!rows.length) return { status: 'missing' }
  // An automatic AVPlayer control is replayed through XVP on the CPU.
  const replay = control && rows[0].kind === 'NATIVE'
  if (rows[0].kind === 'NATIVE') {
    assert.equal(rows[0].text, 'enabled tracks and clock', 'Invalid native observation')
    assert.ok(!forced || ['HLS', 'M3U'].includes(item.container), 'Unexpected native fallback')
    assert.ok(
      !['recover', 'reject'].includes(expect),
      'Native tracks cannot prove this expectation',
    )
    if (replay && rows.length === 1) return { status: 'missing', nativeCheck: true }
  }
  assert.equal(rows.length, replay ? 2 : 1, 'Duplicate matrix rows')
  const { kind, text } = rows.at(-1)
  if (kind === 'FAIL') return { status: 'fail', reason: text }
  if (kind === 'SKIP') {
    assert.ok(expect === 'probe' && text, 'Only probes can be skipped with a reason')
    return { status: 'skip', reason: text }
  }
  if (expect === 'reject') {
    assert.ok(kind === 'REJECT' && /^-?\d+$/.test(text), 'Expected a rejection code')
    const code = Number(text)
    const codes = id === 'missing' ? [404] : id === 'oversize' ? [-1] : [-3, -4]
    // Automatic 404s can surface a platform-specific AVPlayer error. For
    // the other controls, current runs also verify the reader's rejection.
    const checkCode = forced || (hasHeader && id !== 'missing')
    assert.ok(
      Number.isSafeInteger(code) && (!checkCode || codes.includes(code)),
      'Wrong rejection code',
    )
    return { status: 'reject', code }
  }
  if (kind === 'NATIVE' && !control) return { status: 'native' }
  assert.equal(kind, control ? 'CONTROL' : 'SIGNAL', 'Unexpected matrix row type')
  const phases = text.split(', rejoined ')
  assert.equal(phases.length, expect === 'recover' ? 2 : 1, 'Unexpected recovery evidence')
  const row = {
    status: control ? 'control' : 'signal',
    ...samples(item, phases[0], forced || replay, strict),
  }
  if (replay) row.nativeCheck = true
  if (phases.length === 2) row.rejoined = samples(item, phases[1], forced, strict)
  return row
}

function counts(rows) {
  const tally = {
    signal: 0,
    native: 0,
    control: 0,
    reject: 0,
    skip: 0,
    fail: 0,
    missing: 0,
    invalid: 0,
  }
  for (const { status } of rows) tally[status]++
  return tally
}

export function audit(
  catalogue,
  log,
  { mode, selection = 'all', target, revision, strict = false, host: expectedHost },
) {
  assert.ok(['forced', 'automatic'].includes(mode), 'Supply --mode forced or --mode automatic')
  const { key, cases } = JSON.parse(catalogue)
  assert.match(key, /^[a-f0-9]{16}$/)
  const index = new Map(cases.map((item) => [item.id, item]))
  assert.ok(index.size && index.size === cases.length, 'Empty or duplicate catalogue')
  const ids = selection === 'all' ? [...index.keys()] : selection.split(',')
  if (selection === 'all') {
    for (const id of controls.keys()) assert.ok(index.has(id), 'Missing control ' + id)
  }
  const events = new Map(ids.map((id) => [id, []]))
  assert.equal(events.size, ids.length, 'Duplicate selection')
  for (const id of ids) {
    const item = index.get(id)
    assert.ok(item && id, 'Unknown selection ' + id)
    assert.ok(
      controls.has(id)
        ? controls.get(id) === item.expect
        : ['play', 'probe', 'recover'].includes(item.expect),
      'Wrong expectation for ' + id,
    )
    assert.ok(
      item.video &&
        item.audio &&
        (item.video !== 'none' || item.audio !== 'none') &&
        typeof item.stamped === 'boolean',
      'Invalid tracks for ' + id,
    )
    if (['freeze', 'mute'].includes(item.expect)) {
      assert.ok(
        item.stamped && item.video !== 'none' && item.audio !== 'none',
        'Incomplete control ' + id,
      )
    }
  }
  const errors = []
  const catalogueSHA256 = sha256(catalogue)
  const expectedHeader = `XVP MATRIX mode=${mode} cases=${ids.length} key=${key} sha256=${catalogueSHA256}`
  let hasHeader = false
  let host = null
  let hasRows = false
  let started = false
  let test
  for (const line of stripVTControlCharacters(log.toString()).split(/\r?\n/)) {
    const header = /\bXVP MATRIX\b.*$/.exec(line.trim())
    if (header) {
      if (hasHeader) errors.push('Duplicate matrix header')
      if (hasRows || test) errors.push('Matrix header after results')
      // Older SDKs emitted no host. Never infer one from a user-supplied target label.
      const tag = / host=(\S+)$/.exec(header[0])
      if (header[0].slice(0, tag?.index) !== expectedHeader)
        errors.push('Matrix header does not match mode, case count, key or catalogue SHA-256')
      if (tag) {
        if (hosts.has(tag[1])) host = tag[1]
        else errors.push('Unknown matrix host')
      }
      hasHeader = true
      continue
    }
    const outcome =
      /\bcodecMatrix(?:\(\))?['\]]*\s+(started|recorded an issue|passed|failed|skipped)\b/.exec(
        line,
      )?.[1]
    if (outcome === 'started') {
      // Some captures begin at XVP MATRIX. Any Swift start that is present
      // must precede that header and belong to this single test run.
      if (strict && (started || hasHeader || hasRows || test))
        errors.push('Unexpected matrix start')
      started = true
    } else if (outcome === 'recorded an issue') {
      if (strict) errors.push('codecMatrix recorded an issue')
    } else if (outcome) {
      if (test && test !== outcome) errors.push('Conflicting test outcomes')
      else if (strict && test) errors.push('Duplicate matrix outcome')
      test = outcome
    }
    const match =
      /\bXVP (NATIVE|CONTROL|SIGNAL|REJECT|FAIL|SKIP|PASS)\b(?:\s+(\S+))?(?:\s+(.*))?$/.exec(
        line.trim(),
      )
    if (!match) continue
    hasRows = true
    const [, kind, id, text] = match
    if (test) errors.push('Matrix output after test completion')
    if (!events.has(id)) errors.push('Unknown or unselected case ' + id)
    else events.get(id).push({ kind, text })
  }
  if (strict && !hasHeader) errors.push('Missing matrix header')
  if (expectedHost != null && !hosts.has(expectedHost)) errors.push('Unknown --host')
  else if (expectedHost != null && expectedHost !== host)
    errors.push(host == null ? 'Missing matrix host' : 'Unexpected matrix host')
  const policy = { forced: mode === 'forced', hasHeader, strict }
  const results = ids.map((id) => {
    const item = index.get(id)
    const { expect, container, video, audio, stamped, duration, protocol } = item
    const row = { id, expect, fixture: { container, video, audio, stamped, duration, protocol } }
    try {
      return { ...row, ...result(item, events.get(id), policy) }
    } catch (error) {
      return { ...row, status: 'invalid', reason: error.message }
    }
  })
  const totals = counts(results)
  const complete =
    ['passed', 'failed'].includes(test) && !totals.missing && !totals.invalid && !errors.length
  const ok = complete && test === 'passed' && !totals.fail && !(strict && totals.skip)
  return {
    key,
    mode,
    host,
    selection,
    target,
    revision,
    strict,
    hasHeader,
    catalogueSHA256,
    logSHA256: sha256(log),
    test: test ?? 'unfinished',
    complete,
    ok,
    errors,
    total: ids.length,
    counts: totals,
    probes: counts(results.filter((item) => item.expect === 'probe')),
    recovered: results.filter((row) => row.rejoined).length,
    seekChecks: results.filter((row) => row.seekStamp != null || row.audioSeek != null).length,
    results,
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const { values, positionals } = parseArgs({
    allowPositionals: true,
    options: {
      catalogue: { type: 'string' },
      mode: { type: 'string' },
      host: { type: 'string' },
      selection: { type: 'string' },
      target: { type: 'string' },
      revision: { type: 'string' },
      strict: { type: 'boolean' },
    },
  })
  assert.ok(
    values.catalogue && positionals.length === 1,
    'Supply --catalogue cases.json and one test log',
  )
  const report = audit(readFileSync(values.catalogue), readFileSync(positionals[0]), values)
  console.log(JSON.stringify(report, null, 2))
  if (!report.ok) process.exitCode = 1
}
