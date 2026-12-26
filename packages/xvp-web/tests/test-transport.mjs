import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

const picture = (seconds = 6) => `testsrc2=size=320x180:rate=25:duration=${seconds}`
const tone = (seconds = 6) => `sine=frequency=440:sample_rate=48000:duration=${seconds}`
const list = ['-f', 'hls', '-hls_time', '2', '-hls_list_size', '0']
const h264 = ['-c:v', 'libx264', '-preset', 'ultrafast', '-g', '50']
const constant = 'slices=4:nal-hrd=cbr:force-cfr=1'
const rate = ['-b:v', '400k', '-minrate', '400k', '-maxrate', '400k', '-bufsize', '400k']

// Streams as different recorders make them, all of six seconds in three segments.
const streams = {
  // Four slices in a picture, buffering rules, padding, and samples that are not square.
  studio: [[picture(), tone()], h264, ['-x264-params', constant, '-vf', 'setsar=4/3'], rate],
  silent: [[picture()], h264],
  // Pictures at any time, and sound that ends a second early.
  screen: [
    [picture(), tone(5)],
    h264,
    ['-vf', "select='not(eq(mod(n,7),3))'", '-fps_mode', 'vfr'],
    ['-force_key_frames', 'expr:gte(t,n_forced*2)'],
  ],
  // A second language, and few samples in a second.
  languages: [[picture(), tone()], h264, ['-map', '0', '-map', '1', '-map', '1', '-ar', '22050']],
  // The clock of a transport stream starts over after 95 443.7 seconds.
  midnight: [[picture(), tone()], h264, ['-output_ts_offset', '95441', '-muxdelay', '0']],
  // One picture is left for the last segment.
  rest: [[picture(6.04), tone(6.04)], h264],
  // Pictures and sound in segments of their own.
  apart: [
    [picture(), tone()],
    h264,
    ['-map', '0', '-map', '1', '-master_pl_name', 'main.m3u8'],
    ['-var_stream_map', 'a:0,agroup:a,default:yes v:0,agroup:a'],
  ],
}

/** Offer the streams, and one in a codec that only FFmpeg knows, below a path each. */
export function transportStreams(routes) {
  for (const [name, [inputs, ...options]] of [
    ...Object.entries(streams),
    ['broadcast', [[picture()], ['-c:v', 'mpeg2video', '-g', '50']]],
  ]) {
    const dir = mkdtempSync(join(tmpdir(), 'xvp-transport-'))
    try {
      const sources = inputs.flatMap((graph) => ['-f', 'lavfi', '-i', graph])
      const output = name === 'apart' ? 'v%v.m3u8' : 'main.m3u8'
      const settings = [...options.flat(), '-c:a', 'aac', ...list, output]
      execFileSync('ffmpeg', ['-v', 'error', '-nostdin', ...sources, ...settings], { cwd: dir })
      for (const file of readdirSync(dir)) {
        const bytes = readFileSync(join(dir, file))
        routes.set(`/${name}/${file}`, (_, res) => res.end(bytes))
      }
    } finally {
      rmSync(dir, { recursive: true })
    }
  }
}

/** Every stream plays from the first picture to the last one, with its sound. */
export async function checkTransport(page, origin) {
  for (const name of Object.keys(streams)) {
    const seen = await page.evaluate(async (url) => {
      const p = window.player
      const until = async (condition, what) => {
        for (const limit = performance.now() + 10000; !condition();) {
          if (p.playback.state === 'error') throw Error(p.playback.message)
          if (performance.now() > limit) throw Error(`${what}: ${JSON.stringify(p.playback)}`)
          await new Promise(requestAnimationFrame)
        }
      }
      await p.open(url, { protocol: 'hls' })
      await p.play()
      await until(() => p.playback.currentTime > 0.6, 'It did not start')
      const video = document.querySelector('video')
      const shape = video.videoWidth / video.videoHeight
      const heard = video.webkitAudioDecodedByteCount
      const { duration } = p.playback
      p.seek(3.8)
      await until(() => p.playback.state === 'ended', 'It did not end')
      const { currentTime, retries, message } = p.playback
      return { shape, heard, duration, currentTime, retries, message }
    }, `${origin}/${name}/main.m3u8`)
    const text = name + ': ' + JSON.stringify(seen)
    assert.ok(seen.duration > 5.9 && seen.duration < 6.2, text)
    assert.ok(Math.abs(seen.currentTime - seen.duration) < 0.1, text)
    assert.equal(seen.retries, 0, text)
    const wide = name === 'studio' ? 4 / 3 : 1
    assert.ok(Math.abs(seen.shape - (16 / 9) * wide) < 0.02, text)
    if (seen.heard !== undefined) assert.equal(seen.heard > 0, name !== 'silent', text)
  }
  console.log(`Passed ${Object.keys(streams).length} kinds of transport streams without FFmpeg`)
}
