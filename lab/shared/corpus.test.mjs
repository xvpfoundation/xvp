import { test } from 'node:test'
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { corpus } from './generate.mjs'

test('verify the published matrix, local HLS segments and picture timecodes', () => {
  const { dir } = corpus()
  execFileSync('sh', ['script/lab.sh', 'verify', dir], { stdio: 'inherit', timeout: 60000 })
})

test('format probes retain their packet framing, clock origin and audio layouts', () => {
  const { dir, cases } = corpus()
  function fixture(id) {
    const item = cases.find((entry) => entry.id === id)
    assert.equal(item?.expect, 'probe', id)
    assert.ok(Math.abs(item.duration - 6) < 0.2, id)
    return item
  }
  for (const [id, codec, rate, channels] of [
    ['audio-ima-wav', 'adpcm_ima_wav', '11025', 1],
    ['audio-ima-qt', 'adpcm_ima_qt', '44100', 2],
    ['audio-f64be', 'pcm_f64be', '32000', 2],
    ['audio-f64le', 'pcm_f64le', '96000', 4],
  ]) {
    const { streams } = fixture(id)
    assert.equal(streams.length, 1)
    const [audio] = streams
    assert.equal(audio.codec_name, codec)
    assert.equal(audio.sample_rate, rate)
    assert.equal(audio.channels, channels)
  }
  const video = fixture('pts-wrap').streams.find((stream) => stream.codec_type === 'video')
  assert.equal(video.time_base, '1/90000')
  assert.ok(video.start_pts < 0 && video.start_pts + 3.25 * 90000 > 0)
  // M2TS packets have a four-byte prefix ahead of the 188-byte TS packet.
  const m2ts = fixture('bluray-lpcm')
  assert.equal(m2ts.path, '/media/bluray-lpcm.ts')
  const bytes = readFileSync(join(dir, 'bluray-lpcm.ts'))
  for (let i = 0; i < 10; i++) assert.equal(bytes[i * 192 + 4], 0x47)
})
