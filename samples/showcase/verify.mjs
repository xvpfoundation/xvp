// Run after a render. This checks the actual mux, including keyframe positions
// and the silent beat that precedes the reply. Accept additional exports as arguments.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

const shared = fileURLToPath(new URL('../night-signal.mp4', import.meta.url))
const run = (tool, ...args) =>
  execFileSync(tool, ['-v', 'error', ...args], { maxBuffer: 4 * 1024 * 1024 })
for (const path of [shared, ...process.argv.slice(2)]) {
  const { streams, chapters } = JSON.parse(
    run('ffprobe', '-show_streams', '-show_chapters', '-of', 'json', path),
  )
  const [video] = streams
  const audio = streams.filter((s) => s.codec_type === 'audio')
  const subs = streams.filter((s) => s.codec_type === 'subtitle')
  const burned = /-(EN|AR)\.mp4$/.test(path)
  const eight = path.endsWith('-8K.mp4')
  const uhd = /-4K(?:-EN|-AR)?\.mp4$/.test(path)
  assert.equal(video.codec_name, eight ? 'hevc' : 'h264')
  if (eight) assert.equal(video.codec_tag_string, 'hvc1')
  assert.equal(video.width, eight ? 7680 : uhd ? 3840 : 1920)
  assert.equal(video.height, eight ? 4320 : uhd ? 2160 : 1080)
  assert.equal(video.pix_fmt, eight ? 'yuv420p10le' : 'yuv420p')
  for (const key of ['color_space', 'color_transfer', 'color_primaries'])
    assert.equal(video[key], 'bt709')
  assert.equal(video.avg_frame_rate, '24/1')
  assert.equal(+video.nb_frames, 1440)
  assert.equal(+video.duration, 60)
  assert.equal(audio.length, burned ? 1 : path === shared ? 2 : 4)
  if (burned) {
    assert.equal(audio[0].tags.language, path.endsWith('-AR.mp4') ? 'ara' : 'eng')
  } else if (path !== shared) {
    assert.deepEqual(
      audio.map((s) => s.tags.language),
      ['zxx', 'zxx', 'eng', 'ara'],
    )
  }
  assert.equal(subs.length, burned ? 0 : 2)
  for (const track of audio) {
    assert.equal(track.codec_name, 'aac')
    assert.equal(+track.sample_rate, 48000)
    assert.equal(track.channels, 2)
    assert.equal(+track.duration, 60)
  }
  if (!burned) {
    assert.deepEqual(
      chapters.map((c) => +c.start_time),
      [0, 12, 24, 36, 48],
    )
    const keys = JSON.parse(
      run(
        'ffprobe',
        '-select_streams',
        'v',
        '-show_packets',
        '-show_entries',
        'packet=pts_time,flags',
        '-of',
        'json',
        path,
      ),
    )
      .packets.filter((p) => p.flags.includes('K'))
      .map((p) => +p.pts_time)
    for (const c of chapters) assert.ok(keys.includes(+c.start_time))
    if (path === shared)
      assert.deepEqual(
        keys,
        Array.from({ length: 30 }, (_, i) => i * 2),
      )
    assert.deepEqual(
      subs.map((t) => t.tags.language),
      ['eng', 'ara'],
    )
    for (const [i, name] of ['english', path === shared ? 'arabic' : 'narrated-ar'].entries()) {
      const expected = readFileSync(new URL(name + '.srt', import.meta.url), 'utf8')
      const decoded = run('ffmpeg', '-i', path, '-map', '0:s:' + i, '-f', 'srt', '-')
      assert.equal(decoded.toString().trim(), expected.trim())
    }
  }
  // Sample the signal from the finished AAC. Check its position in stereo
  // as well as the gap in the main mix.
  const pcm = run('ffmpeg', '-ss', '26', '-t', '7', '-i', path, '-map', '0:a:0', '-f', 'f32le', '-')
  function energy(s) {
    const from = Math.round((s - 26) * 48000)
    const power = [0, 0]
    for (let i = from; i < from + 9600; i++) {
      power[0] += pcm.readFloatLE(i * 8) ** 2
      power[1] += pcm.readFloatLE(i * 8 + 4) ** 2
    }
    return power
  }
  const [left, right] = energy(27)
  const reply = energy(31.5)
  assert.ok(left > right && reply[1] > reply[0])
  assert.ok(reply[1] > 100 * energy(30.8)[1])
  // Track the turquoise flash above the right-hand mountain ridge on frame 757.
  const patch = run(
    'ffmpeg',
    '-ss',
    '31.458333',
    '-i',
    path,
    '-frames:v',
    '2',
    '-vf',
    'scale=960:540,crop=40:40:620:268',
    '-pix_fmt',
    'rgb24',
    '-f',
    'rawvideo',
    '-',
  )
  function cyan(frame) {
    let sum = 0
    for (let i = 0; i < 1600; i++) {
      const offset = 3 * (frame * 1600 + i)
      sum += patch[offset + 1] - patch[offset]
    }
    return sum / 1600
  }
  assert.ok(cyan(1) - cyan(0) > 20, 'Missing or mistimed flash at 31.500 s')
  run('ffmpeg', '-xerror', '-i', path, '-map', '0:v', '-map', '0:a', '-f', 'null', '-')
  console.log('Verified', path)
}
