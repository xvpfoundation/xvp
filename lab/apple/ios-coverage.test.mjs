import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { audit } from './ios-coverage.mjs'

const host = 'tvos-simulator'
const streams = [
  { codec_type: 'video', codec_name: 'av1' },
  { codec_type: 'audio', codec_name: 'opus' },
]
const movie = { video: 'av1', audio: 'opus', protocol: 'file', stamped: true, duration: 6, streams }
const cases = [
  { id: 'film', expect: 'play', ...movie },
  { id: 'frozen-picture', expect: 'freeze', ...movie },
  { id: 'muted-track', expect: 'mute', ...movie },
  ...['truncated', 'garbage', 'missing', 'oversize'].map((id) => ({
    id,
    expect: 'reject',
    ...movie,
  })),
]
const key = '1234567890abcdef'
const picture =
  'CPU video span 0.6, stamps 0...2, audio span 0.5, PCM 0.5s, peak 500, seek stamp 13, resumed video 0.2 audio 0.1'
function matrix(items) {
  const catalogue = Buffer.from(JSON.stringify({ key, cases: items }))
  const digest = createHash('sha256').update(catalogue).digest('hex')
  const header = `XVP MATRIX mode=forced cases=${items.length} key=${key} sha256=${digest} host=${host}`
  const forced = [
    header,
    'XVP SIGNAL film ' + picture,
    'XVP CONTROL frozen-picture ' +
      picture.replace('0...2', '0...0').replace('stamp 13', 'stamp 0'),
    'XVP CONTROL muted-track ' + picture.replace('peak 500', 'peak 0'),
    'XVP REJECT truncated -3',
    'XVP REJECT garbage -4',
    'XVP REJECT missing 404',
    'XVP REJECT oversize -1',
    '✔ Test codecMatrix() passed after 20 seconds.',
  ]
  return { catalogue, forced: forced.join('\n') }
}

const decoders = new Set(['libdav1d', 'opus', 'pgssub'])
function enable(codec) {
  const aliases = { mp1: 'mp1float', mp3: 'mp3float', dts: 'dca', amr_nb: 'amrnb', amr_wb: 'amrwb' }
  if (codec !== 'none') decoders.add(aliases[codec] ?? codec)
}
function sample(group, file, video = 'none', audio = 'none') {
  enable(video)
  enable(audio)
  const pictureFields =
    video === 'none' ? 'frames=0 videoSpan=0 changed=false' : 'frames=8 videoSpan=0.5 changed=true'
  const audioFields =
    audio === 'none'
      ? 'buffers=0 audioSpan=0 pcm=0 signal=0 peak=0'
      : 'buffers=10 audioSpan=0.2 pcm=0.3 signal=0.15 peak=400'
  const sampleHeader = `XVP CONFORMANCE PASS host=${host} group=${group} file=${file} video=${video} audio=${audio}`
  return `${sampleHeader} decoder=CPU clock=0.42 ${pictureFields} ${audioFields}`
}
const manifest = JSON.parse(readFileSync(new URL('../shared/conformance.json', import.meta.url)))
const clips = [
  ...manifest.map(({ codec, kind, variant, container }) => {
    const file = [codec, variant].filter(Boolean).join('-') + '.' + container
    return kind === 'audio'
      ? sample('conformance', file, 'none', codec)
      : sample('conformance', file, codec, { h263i: 'mp3', rv30: 'cook' }[codec])
  }),
  ...'aac_latm.ts ac3.ac3 dts.dts eac3.eac3 mlp.mkv pcm_s32be.aiff ra_144.mkv'
    .split(' ')
    .map((file) => sample('extra', file, 'none', file.split('.')[0])),
  sample('extra', 'msrle.avi', 'msrle'),
  ...['h264', 'hevc', 'm4v', 'mpeg2video'].map((ext) =>
    sample('elementary', 'clip.' + ext, ext === 'm4v' ? 'mpeg4' : ext),
  ),
  sample('elementary', 'nb.amr', 'none', 'amr_nb'),
  sample('elementary', 'wb.amr', 'none', 'amr_wb'),
]
const conformance = [
  'Test localConformance(_:) started.',
  ...clips,
  'Test localConformance(_:) with 42 test cases passed after 23 seconds.',
].join('\r\n')

function optional(method, files) {
  const lines = ['Test optional' + method + '() started.']
  for (const [file, codec] of Object.entries(files)) {
    enable(codec)
    const prefix = 'XVP OPTIONAL ' + file + ' '
    const image = codec === 'vvc'
    lines.push(
      prefix +
        'codec=' +
        codec +
        ' ' +
        (image ? '480x320' : '1ch 8000Hz') +
        ' duration=6 CPU host=' +
        host,
    )
    for (const start of [0, image ? 4 : 3])
      lines.push(
        prefix +
          'from=' +
          start +
          ' clock=' +
          (start + 0.21) +
          ' ' +
          (image
            ? 'videoSpan=0.24 changed=true'
            : 'audioSpan=0.5 PCM=0.6 signal=0.3 peak=700 span=0.6 overlap=0 gap=0'),
      )
  }
  return [...lines, 'Test optional' + method + '() passed after 1 second.'].join('\n')
}
const probes = [
  optional('VVC', { 'h266.mp4': 'vvc' }),
  optional('APE', { 'sample.ape': 'ape' }),
  optional('AMRNB', { 'nb.amr': 'amr_nb' }),
  optional('AMRWB', { 'wb.amr': 'amr_wb' }),
  optional('Speech', {
    'amr-nb.3gp': 'amr_nb',
    'amr-wb.3gp': 'amr_wb',
    'gsm.mov': 'gsm',
    'gsm-ms.wav': 'gsm_ms',
    'speex.flv': 'speex',
  }),
].join('\n')
const config = [...decoders]
  .map((codec) => '#define CONFIG_' + codec.toUpperCase() + '_DECODER 1')
  .join('\n')
const { catalogue, forced } = matrix(cases)
const run = (opts = {}) =>
  audit({ host, config, catalogue, forced: probes + '\n' + forced, conformance, ...opts })

test('credits only configured, unambiguous decoder names with measured CPU samples', () => {
  const report = run()
  assert.equal(report.ok, true)
  assert.deepEqual(report.decoders.bySource, { matrix: 2, optional: 7, conformance: 40 })
  assert.equal(report.decoders.observed, 47)
  assert.deepEqual(report.decoders.subtitles, ['pgssub'])
  assert.deepEqual(report.decoders.evidence.amrnb, {
    codec: 'amr_nb',
    kind: 'audio',
    optional: 'optional/nb.amr',
    conformance: 'elementary/nb.amr',
  })
  assert.deepEqual(report.conformance.groups, { conformance: 28, extra: 8, elementary: 6 })
  const ambiguous = matrix([{ ...cases[0], streams: [...streams, streams[1]] }, ...cases.slice(1)])
  const result = run({ ...ambiguous, forced: probes + '\n' + ambiguous.forced })
  assert.equal(result.ok, false)
  assert.deepEqual(result.decoders.missing, ['opus'])
})

test('requires a byte-matched strict matrix and the same measured host throughout', () => {
  assert.equal(run({ catalogue: catalogue + '\n' }).ok, false)
  assert.equal(
    run({ forced: probes + '\n' + forced.replace('resumed video 0.2', 'resumed video 0') }).matrix
      .ok,
    false,
  )
  assert.throws(() => run({ host: 'tvos-device' }))
  for (const other of ['ios-simulator', 'macos']) {
    const log = (probes + '\n' + forced).replaceAll(host, other)
    assert.equal(run({ host: other, forced: log }).ok, false)
    const text = conformance.replaceAll(host, other)
    assert.equal(run({ host: other, forced: log, conformance: text }).ok, true)
    assert.equal(
      run({ host: other, forced: log.replace(other, host), conformance: text }).ok,
      false,
    )
  }
})

test('rejects missing variants even with another witness for the same codec', () => {
  const missing = run({
    conformance: conformance.replace(
      clips.find((line) => line.includes('atrac3p-oma.oma')),
      '',
    ),
  })
  assert.deepEqual(missing.conformance.missing, ['conformance/atrac3p-oma.oma'])
  assert.deepEqual(missing.decoders.missing, [])
  assert.equal(missing.ok, false)
  for (const text of [
    conformance.replace(clips[0], clips[0] + '\n' + clips[0]),
    conformance.replace('audio=mp3', 'audio=none'),
    conformance.replace('decoder=CPU', 'decoder=VideoToolbox'),
    conformance.replace('changed=true', 'changed=false'),
    conformance.replace('clock=0.42', 'clock=NaN'),
    conformance.replace('signal=0.15', 'signal=0.001'),
    conformance.replace('peak=400', 'peak=32'),
    conformance.replace('frames=0', 'frames=6'),
    conformance.replace('42 test cases', '41 test cases'),
    conformance.replace('PASS', 'FAIL'),
    conformance.replace('passed', 'failed'),
  ])
    assert.equal(run({ conformance: text }).ok, false)
})

test('optional samples require both windows, correct target and a passing method', () => {
  for (const text of [
    probes.replace('from=4', 'from=0'),
    probes.replace('from=3 clock=3.21', 'from=3 clock=3.01'),
    probes.replace('PCM=0.6', 'PCM=0.01'),
    probes.replace('span=0.6', 'span=0.3'),
    probes.replace('overlap=0', 'overlap=0.02'),
    probes.replace('gap=0', 'gap=0.001'),
    probes.replace(' span=0.6 overlap=0 gap=0', ''),
    probes.replace('peak=700', 'peak=0'),
    probes.replace('optionalVVC() passed', 'optionalVVC() failed'),
    probes.replace('changed=true', 'changed=false'),
    probes.replace(/XVP OPTIONAL nb\.amr[^\n]+/g, ''),
  ])
    assert.equal(run({ forced: text + '\n' + forced }).ok, false)
})

test('lists absent and ambiguous decoder names separately and rejects empty switches', () => {
  const missing = run({
    config: config + '\n#define CONFIG_UNTESTED_DECODER 1\n#define CONFIG_OFF_DECODER 0',
  })
  assert.deepEqual(missing.decoders.missing, ['untested'])
  assert.equal(missing.ok, false)
  const duplicate = run({ config: config + '\n#define CONFIG_AV1_DECODER 1' })
  assert.deepEqual(duplicate.decoders.unmatched, ['av1'])
  assert.equal(duplicate.ok, false)
  assert.throws(() => run({ config: '' }))
  assert.throws(() => run({ config: config + '\n#define CONFIG_OPUS_DECODER 0' }))
})

test('keeps suite outcomes separate and never copies raw log diagnostics to the report', () => {
  const combined =
    probes + '\n' + forced + '\nTest run with 21 tests in 4 suites failed after 90 seconds.'
  const report = run({ forced: combined })
  assert.equal(report.ok, true)
  assert.equal(report.suites.forced, 'failed')
  const failed = run({
    forced: combined.replace(
      /XVP SIGNAL film.*/,
      'XVP FAIL film /private/token\nXVP FAIL https://example.invalid/secret',
    ),
    conformance: conformance + '\nXVP CONFORMANCE FAIL https://example.invalid/secret',
  })
  assert.equal(failed.ok, false)
  assert.doesNotMatch(JSON.stringify(failed), /private|token|https:|secret/)
})
