// Audit measured Apple CPU playback against one generated FFmpeg configuration.
// Keep the original /api/cases bytes. The forced matrix hashes the whole response.
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'
import { parseArgs, stripVTControlCharacters } from 'node:util'
import { audit as matrixAudit } from './ios-matrix.mjs'

const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex')
const hosts = ['ios-simulator', 'tvos-simulator', 'macos']
const manifest = readFileSync(new URL('../shared/conformance.json', import.meta.url))
const clip = (group, file, video, audio, method = 'localConformance(_:)') => ({
  group,
  file,
  video,
  audio,
  method,
})
export const conformanceClips = [
  ...JSON.parse(manifest).map(({ codec, variant, container, kind }) => {
    const file = codec + (variant ? '-' + variant : '') + '.' + container
    const companion = { 'h263i.avi': 'mp3', 'rv30.rm': 'cook' }[file]
    return clip(
      'conformance',
      file,
      kind === 'video' ? codec : 'none',
      kind === 'audio' ? codec : (companion ?? 'none'),
    )
  }),
  ...'aac_latm.ts ac3.ac3 dts.dts eac3.eac3 mlp.mkv pcm_s32be.aiff ra_144.mkv'
    .split(' ')
    .map((file) => clip('extra', file, 'none', file.split('.')[0])),
  clip('extra', 'msrle.avi', 'msrle', 'none'),
  ...['h264', 'hevc', 'm4v', 'mpeg2video'].map((ext) =>
    clip('elementary', 'clip.' + ext, ext === 'm4v' ? 'mpeg4' : ext, 'none'),
  ),
  clip('elementary', 'nb.amr', 'none', 'amr_nb'),
  clip('elementary', 'wb.amr', 'none', 'amr_wb'),
]
export const optionalClips = [
  clip('optional', 'h266.mp4', 'vvc', 'none', 'optionalVVC()'),
  ...[
    ['sample.ape', 'ape', 'optionalAPE()'],
    ['nb.amr', 'amr_nb', 'optionalAMRNB()'],
    ['wb.amr', 'amr_wb', 'optionalAMRWB()'],
    ['amr-nb.3gp', 'amr_nb'],
    ['amr-wb.3gp', 'amr_wb'],
    ['gsm.mov', 'gsm'],
    ['gsm-ms.wav', 'gsm_ms'],
    ['speex.flv', 'speex'],
  ].map(([file, audio, method = 'optionalSpeech()']) =>
    clip('optional', file, 'none', audio, method),
  ),
]

function measurements(text, fields) {
  const pairs = text.split(' ').map((field) => field.split('='))
  assert.ok(pairs.map(([key]) => key).join(' ') === fields, 'Missing or unexpected fields')
  return Object.fromEntries(
    pairs.map(([key, value, ...extra]) => {
      assert.ok(!extra.length, 'Malformed measurement')
      if (key === 'changed') {
        assert.ok(['true', 'false'].includes(value), 'Missing motion check')
        return [key, value === 'true']
      }
      assert.ok(
        /^\d+(?:\.\d+)?(?:e[+-]?\d+)?$/i.test(value) && Number.isFinite(+value),
        'Invalid number',
      )
      if (['frames', 'buffers', 'peak'].includes(key))
        assert.ok(Number.isSafeInteger(+value), 'Invalid count')
      return [key === 'PCM' ? 'pcm' : key, +value]
    }),
  )
}

function sound({ audioSpan, pcm, signal, peak }) {
  assert.ok(
    audioSpan >= 0.2 &&
      pcm >= 0.25 &&
      signal >= 0.02 &&
      signal <= pcm + 1e-6 &&
      peak > 32 &&
      peak <= 32768,
    'Insufficient PCM signal',
  )
}

function startup({ group, file, video, audio }, rows, host) {
  const prefix = `PASS host=${host} group=${group} file=${file} video=${video} audio=${audio} decoder=CPU `
  assert.ok(
    rows.length === 1 && rows[0].startsWith(prefix),
    'Expected one CPU pass with the selected tracks and host',
  )
  const m = measurements(
    rows[0].slice(prefix.length),
    'clock frames videoSpan changed buffers audioSpan pcm signal peak',
  )
  assert.ok(m.clock >= 0.4, 'Insufficient clock progress')
  if (video === 'none') assert.ok(!m.frames && !m.videoSpan && !m.changed, 'Unexpected picture')
  else assert.ok(m.frames >= 2 && m.videoSpan >= 0.4 && m.changed, 'Insufficient motion')
  if (audio === 'none')
    assert.ok(!m.buffers && !m.audioSpan && !m.pcm && !m.signal && !m.peak, 'Unexpected audio')
  else {
    assert.ok(m.buffers >= 2, 'Insufficient buffers')
    sound(m)
  }
}

function seekPair({ video, audio }, rows, host) {
  assert.ok(rows.length === 3, 'Expected one header and two playback windows')
  const image = video !== 'none'
  const header =
    /^codec=(\w+) (?:([1-9]\d*x[1-9]\d*)|[1-9]\d*ch [1-9]\d*Hz) duration=([\d.e+-]+) CPU host=(\S+)$/.exec(
      rows[0],
    )
  assert.ok(
    header && header[4] === host && header[1] === (image ? video : audio) && !!header[2] === image,
    'Wrong format or host',
  )
  const duration = Number(header[3])
  assert.ok(Number.isFinite(duration) && duration >= 1, 'Invalid duration')
  for (const [index, line] of rows.slice(1).entries()) {
    const m = measurements(
      line,
      image
        ? 'from clock videoSpan changed'
        : 'from clock audioSpan PCM signal peak span overlap gap',
    )
    const target = index * duration * (image ? 2 / 3 : 0.5)
    assert.ok(
      Math.abs(m.from - target) < 0.1 && m.clock >= m.from + 0.2,
      'Wrong seek target or stalled clock',
    )
    if (image) assert.ok(m.videoSpan >= 0.2 && m.changed, 'Insufficient motion')
    else {
      sound(m)
      assert.ok(
        m.span >= m.audioSpan &&
          Math.abs(m.span - m.pcm) < 0.001 &&
          m.overlap < 0.001 &&
          m.gap < 0.001,
        'Discontinuous submitted PCM',
      )
    }
  }
}

// Swift prints the optional sample windows in defer, even on failure. Bind each
// row to the named test and require its final pass before crediting a track.
function named(text, tag, clips, host) {
  const tests = new Map(clips.map((c) => [c.method, []]))
  const inputs = new Map(clips.map((c) => [c.group + '/' + c.file, { clip: c, rows: [] }]))
  assert.equal(inputs.size, clips.length, 'Duplicate input in manifest')
  let unexpected = 0
  for (const line of text.split(/\r?\n/)) {
    const method =
      /\bTest (\w+\([^)]*\)) (?:with (\d+) test cases? )?(started|failed|skipped|recorded an issue|passed)\b/.exec(
        line,
      )
    if (method && tests.has(method[1])) tests.get(method[1]).push(method[3] + (method[2] ?? ''))
    const sample = /\bXVP (OPTIONAL|CONFORMANCE)\b *(.*)$/.exec(line.trim())
    if (sample?.[1] !== tag) continue
    const value = sample[2]
    const key =
      tag === 'OPTIONAL'
        ? 'optional/' + value.split(' ', 1)[0]
        : / group=(\S+) file=(\S+)/.exec(value)?.slice(1).join('/')
    const input = inputs.get(key)
    if (!input || tests.get(input.clip.method).join() !== 'started') unexpected++
    else input.rows.push(tag === 'OPTIONAL' ? value.slice(input.clip.file.length + 1) : value)
  }
  const missing = []
  const invalid = []
  const valid = []
  for (const [name, { clip: item, rows }] of inputs) {
    if (!rows.length) {
      missing.push(name)
      continue
    }
    try {
      const expected = tag === 'OPTIONAL' ? 'started,passed' : 'started,passed' + clips.length
      assert.ok(tests.get(item.method).join() === expected, 'No unique passing test')
      if (tag === 'OPTIONAL') seekPair(item, rows, host)
      else startup(item, rows, host)
      valid.push({ ...item, id: name })
    } catch (error) {
      if (!(error instanceof assert.AssertionError)) throw error
      invalid.push({ name, reason: error.message })
    }
  }
  const groups = Object.fromEntries(
    [...new Set(clips.map((c) => c.group))].map((group) => [
      group,
      valid.filter((c) => c.group === group).length,
    ]),
  )
  return {
    valid,
    summary: {
      total: clips.length,
      passed: valid.length,
      groups,
      missing,
      invalid,
      unexpected,
      ok: !unexpected && valid.length === clips.length,
    },
  }
}

function matrixTracks(catalogue, matrix) {
  if (!matrix.ok) return []
  const cases = JSON.parse(catalogue).cases
  const tracks = []
  for (const [index, row] of matrix.results.entries()) {
    const item = cases[index]
    if (
      row.status !== 'signal' ||
      item.protocol !== 'file' ||
      !['play', 'probe'].includes(item.expect)
    )
      continue
    assert.match(item.id, /^[a-zA-Z0-9._-]+$/)
    const input = { id: item.id }
    for (const kind of ['video', 'audio']) {
      // A stream list alone cannot identify which alternate track was selected.
      const streams = item.streams?.filter(
        (s) => s.codec_type === kind && !s.disposition?.attached_pic,
      )
      if (row[kind] && streams?.length === 1 && streams[0].codec_name === item[kind])
        input[kind] = item[kind]
    }
    tracks.push(input)
  }
  return tracks
}

const aliases = {
  av1: 'libdav1d',
  dts: 'dca',
  flv1: 'flv',
  mp1: 'mp1float',
  mp2: 'mp2float',
  mp3: 'mp3float',
  amr_nb: 'amrnb',
  amr_wb: 'amrwb',
}
export function decoders(config, sources) {
  const switches = new Map()
  for (const line of config.toString().split(/\r?\n/)) {
    if (!/^#define CONFIG_\w+_DECODER\b/.test(line)) continue
    const match = /^#define CONFIG_(\w+)_DECODER ([01])$/.exec(line)
    assert.ok(match && !switches.has(match[1]), 'Invalid or duplicate decoder definition')
    switches.set(match[1], match[2])
  }
  const enabled = new Set(
    [...switches].filter(([, flag]) => flag === '1').map(([name]) => name.toLowerCase()),
  )
  const subtitles = ['dvbsub', 'dvdsub', 'pgssub'].filter((name) => enabled.delete(name))
  assert.ok(enabled.size, 'No enabled audio/video decoders')
  const evidence = Object.create(null)
  const unmatched = new Set()
  for (const [source, items] of Object.entries(sources)) {
    for (const item of items) {
      for (const kind of ['video', 'audio']) {
        const codec = item[kind]
        if (!codec || codec === 'none') continue
        assert.match(codec, /^[a-z0-9_]+$/)
        // A build with both e.g. mp3 and mp3float cannot credit either
        // implementation from the FFmpeg codec ID alone.
        const choices = [codec, aliases[codec]].filter((name) => enabled.has(name))
        if (choices.length !== 1) {
          unmatched.add(codec)
          continue
        }
        const record = (evidence[choices[0]] ??= { codec, kind })
        assert.ok(record.codec === codec && record.kind === kind, 'Conflicting codec identity')
        record[source] ??= item.id
      }
    }
  }
  const missing = [...enabled].filter((name) => !evidence[name]).sort()
  const video = Object.values(evidence).filter((row) => row.kind === 'video').length
  const observed = Object.keys(evidence).length
  const bySource = Object.fromEntries(
    Object.keys(sources).map((name) => [
      name,
      Object.values(evidence).filter((row) => row[name]).length,
    ]),
  )
  return {
    enabled: enabled.size,
    observed,
    video,
    audio: observed - video,
    bySource,
    missing,
    unmatched: [...unmatched].sort(),
    subtitles,
    evidence,
  }
}

// A passed playback probe does not imply a successful Xcode suite.
function suite(text) {
  const outcomes = [
    ...text.matchAll(/\bTest run with \d+ tests? in \d+ suites? (passed|failed)\b/g),
  ].map((m) => m[1])
  if (outcomes.includes('failed') || /\*\* TEST (?:EXECUTE )?FAILED \*\*/.test(text))
    return 'failed'
  return outcomes.length ? 'passed' : 'unknown'
}

export function audit({ catalogue, forced, conformance, config, host }) {
  assert.ok(hosts.includes(host), 'Expected an Apple simulator or macOS host')
  const matrix = matrixAudit(catalogue, forced, { mode: 'forced', host, strict: true })
  const forcedText = stripVTControlCharacters(forced.toString())
  const localText = stripVTControlCharacters(conformance.toString())
  const optional = named(forcedText, 'OPTIONAL', optionalClips, host)
  const local = named(localText, 'CONFORMANCE', conformanceClips, host)
  const registry = decoders(config, {
    matrix: matrixTracks(catalogue, matrix),
    optional: optional.valid,
    conformance: local.valid,
  })
  const { key, total, counts, test, ok, catalogueSHA256 } = matrix
  return {
    ok:
      ok &&
      optional.summary.ok &&
      local.summary.ok &&
      !registry.missing.length &&
      !registry.unmatched.length,
    host,
    key,
    catalogueSHA256,
    manifestSHA256: sha256(manifest),
    configSHA256: sha256(config),
    forcedSHA256: sha256(forced),
    conformanceSHA256: sha256(conformance),
    suites: { forced: suite(forcedText), conformance: suite(localText) },
    matrix: {
      total,
      counts,
      test,
      ok,
      host: matrix.host,
      errors: matrix.errors.map((message) =>
        message.replace(/^Unknown or unselected case .*/, 'Unknown or unselected case'),
      ),
    },
    optional: optional.summary,
    conformance: local.summary,
    decoders: registry,
    scope:
      'Named CPU tests only. A matching configured decoder name does not prove binary provenance, decoder dispatch, every profile, output fidelity or physical display performance.',
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    const { values } = parseArgs({
      options: Object.fromEntries(
        ['host', 'catalogue', 'forced', 'conformance', 'config'].map((key) => [
          key,
          { type: 'string' },
        ]),
      ),
    })
    const { host, ...paths } = values
    const inputs = Object.fromEntries(
      Object.entries(paths).map(([key, path]) => [key, readFileSync(path)]),
    )
    const report = audit({ host, ...inputs })
    console.log(JSON.stringify(report, null, 2))
    if (!report.ok) process.exitCode = 1
  } catch {
    // Input exceptions can carry full paths and raw log text.
    console.error(
      'Invalid input. Supply --host ios-simulator|tvos-simulator|macos --catalogue cases.json --forced forced.log --conformance conformance.log --config config_components.h',
    )
    process.exitCode = 1
  }
}
