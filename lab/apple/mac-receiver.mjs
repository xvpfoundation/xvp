// Validate a raw AppKit receiver trial independently of its final pass flag.
// Keep deliberately delayed main-actor controls separate from the receiver gate.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'

function fields(line, keys) {
  const parts = line.slice('XVP RECEIVER '.length).split(' ')
  assert.deepEqual(
    parts.map((p) => p.split('=')[0]),
    keys.split(' '),
    'Unexpected fields',
  )
  return Object.fromEntries(
    parts.map((part) => {
      const [key, value, ...extra] = part.split('=')
      assert.equal(extra.length, 0)
      if (key === 'route') return [key, value]
      if (key === 'background') {
        assert.ok(value === 'true' || value === 'false')
        return [key, value === 'true']
      }
      const number = Number(value)
      assert.ok(value && Number.isFinite(number), 'Missing measurement')
      if (!['pause', 'clock', 'worst'].includes(key)) {
        assert.ok(Number.isSafeInteger(number) && number >= 0, 'Invalid count')
      }
      return [key, number]
    }),
  )
}

export function receiverReport(raw, decoder, length) {
  assert.ok(['cpu', 'vt', 'asset'].includes(decoder))
  assert.ok(['long', 'short'].includes(length))
  const seconds = length === 'long' ? 120 : 12
  const order = seconds === 120 ? [true] : [false, true, true, false]
  assert.doesNotMatch(raw, /^INVALID /m)
  const lines = raw
    .trim()
    .split(/\r?\n/)
    .filter(
      (line) => line.startsWith('XVP RECEIVER ') || line.startsWith('XVP Mac display visibility='),
    )
  const next = () => {
    const line = lines.shift()
    assert.ok(line, 'Incomplete trial')
    return line
  }
  const runs = order.map((background) => {
    assert.equal(next(), 'XVP Mac display visibility=visible')
    let dropped = 0,
      previous = 0,
      frames = 0
    const pauses = [],
      losses = []
    while (true) {
      let line = next()
      if (line.startsWith('XVP RECEIVER pause=')) {
        const pause = fields(line, 'pause clock')
        const expected = [3, 8][pauses.length]
        assert.ok(
          pause.pause >= expected && pause.pause < expected + 1 && pause.clock >= 0.18,
          'Missed pause',
        )
        pauses.push(pause)
        continue
      }
      if (line.startsWith('XVP RECEIVER second=')) {
        const loss = fields(line, 'second newDrops total')
        assert.ok(loss.second > previous && loss.second <= seconds, 'Invalid loss interval')
        assert.equal(
          pauses.length,
          Number(loss.second > 3) + Number(loss.second > 8),
          'Out of order loss',
        )
        assert.ok(loss.newDrops > 0 && loss.total >= frames)
        previous = loss.second
        frames = loss.total
        dropped += loss.newDrops
        assert.ok(dropped <= frames)
        losses.push(loss)
        continue
      }
      assert.equal(pauses.length, 2, 'Missing pauses')
      let pcm
      if (decoder === 'asset') {
        pcm = fields(line, 'nativePCM').nativePCM
        assert.ok(pcm >= seconds * 48000 && pcm < (seconds + 1) * 48000, 'Missing native PCM')
        line = next()
      }
      const row = fields(
        line,
        'route background audio lateAudio delivered late worst total drops corrupt checks cpuNS peak energyNJ wakeups',
      )
      assert.equal(row.route, decoder)
      assert.equal(row.background, background)
      assert.equal(row.checks, seconds + 2)
      const expected = seconds * 60
      assert.ok(row.delivered >= expected && row.delivered < expected + 60)
      assert.ok(row.lateAudio <= row.audio)
      if (decoder === 'asset') {
        assert.ok(row.audio > 0 && row.audio <= pcm)
        row.nativePCM = pcm
      } else {
        assert.ok(row.audio >= seconds * 46)
      }
      assert.ok(row.total >= expected - 1 && row.total >= frames && row.total <= row.delivered)
      assert.ok(row.late <= row.delivered && row.late > 0 === row.worst < 0)
      assert.ok(row.drops >= dropped && row.drops <= row.total && row.corrupt <= row.total)
      assert.ok(row.cpuNS > 0 && row.peak > 0)
      const pass = !row.late && !row.lateAudio && !row.drops && !row.corrupt
      return { ...row, pauses, losses, afterLastTick: row.drops - dropped, pass }
    }
  })
  const pass = runs.every((row) => !row.background || row.pass)
  assert.equal(next(), 'XVP RECEIVER finished backgroundClean=' + pass)
  assert.equal(lines.length, 0)
  return { pass, runs }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [file, decoder, length] = process.argv.slice(2)
  const report = receiverReport(readFileSync(file, 'utf8'), decoder, length)
  console.log(JSON.stringify(report))
  if (!report.pass) process.exitCode = 1
}
