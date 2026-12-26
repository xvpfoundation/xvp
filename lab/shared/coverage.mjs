// The player reports the selected decoder, not a per-packet trace. Credit
// only the software half of mixed playback, with evidence from that track.
import assert from 'node:assert/strict'

const softwareTracks = new Map([
  ['FFmpeg · WASM', ['video', 'audio']],
  ['WASM video + WebCodecs', ['video']],
  ['WASM video + XVP audio', ['video']],
  ['WebCodecs + WASM audio', ['audio']],
  ['XVP video + WASM audio', ['audio']],
])

function measured(item, row, kind) {
  if (
    !Number.isFinite(row.seekClockMs) ||
    row.seekClockMs < 0 ||
    !Number.isFinite(row.seekMs) ||
    row.seekMs < row.seekClockMs
  )
    return false
  if (kind === 'audio')
    return [row.peak, row.seekPeak].every((n) => Number.isFinite(n) && n > 0.001)
  return (
    row.motion === true &&
    Number.isInteger(row.frames) &&
    row.frames >= 2 &&
    (!item.stamped ||
      (Number.isFinite(row.pictureSeconds) && Math.abs(row.pictureSeconds - 3.25) <= 0.25))
  )
}

export function coverage(catalogue, runs) {
  assert.ok(runs.length && runs[0].build, 'Supply at least one player report')
  const { build } = runs[0]
  const files = new Map()
  const evidence = Object.create(null)
  for (const item of catalogue.cases) {
    if (item.protocol !== 'file' || !['play', 'probe'].includes(item.expect)) continue
    const tracks = {}
    for (const kind of ['video', 'audio']) {
      if (item[kind] === 'none') continue
      const streams = item.streams.filter(
        (s) => s.codec_type === kind && !s.disposition?.attached_pic,
      )
      assert.equal(streams[0]?.codec_name, item[kind], 'Unexpected primary track for ' + item.id)
      // The audio-tracks probe changes the selected stream before playing.
      const selected = kind === 'audio' && item.id === 'audio-tracks' ? 1 : 0
      const name = streams[selected]?.codec_name
      assert.ok(name, 'Missing track for ' + item.id)
      tracks[kind] = name
      evidence[name] ??= {}
    }
    files.set(item.id, { ...item, tracks })
  }
  for (const run of runs) {
    assert.equal(run.key, catalogue.key, 'Different catalogue')
    assert.equal(run.build, build, 'Different player build')
    assert.ok(
      run.finished && run.total > 0 && run.results.length === run.total,
      'Incomplete report',
    )
    assert.ok(['full', 'smoke', 'selection'].includes(run.mode), 'Expected a playback report')
    assert.ok([true, false, undefined].includes(run.software), 'Invalid software flag')
    const mode = run.software ? 'forced' : 'automatic'
    for (const row of run.results) {
      const item = files.get(row.id)
      if (!item || row.status !== 'pass' || row.expect !== item.expect) continue
      if (run.software && row.decoder !== 'FFmpeg · WASM') continue
      for (const kind of softwareTracks.get(row.decoder) ?? []) {
        const name = item.tracks[kind]
        if (!name || !measured(item, row, kind)) continue
        evidence[name][mode] ??= {
          id: row.id,
          kind,
          browser: run.browser,
          version: run.version,
          started: run.started,
          iteration: row.iteration,
          decoder: row.decoder,
        }
      }
    }
  }
  const names = Object.keys(evidence).sort()
  const missing = names.filter((name) => !evidence[name].automatic && !evidence[name].forced)
  return {
    key: catalogue.key,
    build,
    files: files.size,
    codecs: names.length,
    automatic: names.filter((name) => evidence[name].automatic).length,
    forced: names.filter((name) => evidence[name].forced).length,
    observed: names.length - missing.length,
    missing,
    evidence,
  }
}
