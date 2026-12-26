import { execFileSync } from 'node:child_process'
import { mkdtempSync, readdirSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'

// Two same-language mixes, distinguished by disposition and by signal.
// The tones stand in for narration. No title or bitrate identifies the role.
export function roleFixtures(routes) {
  const cwd = mkdtempSync(join(tmpdir(), 'xvp-audio-role-'))
  const encode = (args) => execFileSync('ffmpeg', ['-v', 'error', ...args], { cwd, timeout: 15000 })
  try {
    encode([
      ...[375, 750].flatMap((hz) => [
        '-f',
        'lavfi',
        '-i',
        'sine=frequency=' + hz + ':sample_rate=48000:duration=6',
      ]),
      '-map',
      '0:a',
      '-map',
      '1:a',
      '-c:a',
      'aac',
      '-b:a',
      '64k',
      '-metadata:s:a:0',
      'language=eng',
      '-metadata:s:a:1',
      'language=eng',
      '-disposition:a:0',
      'default',
      '-disposition:a:1',
      'visual_impaired',
      '-f',
      'matroska',
      'mixes.mka',
    ])
    encode([
      '-i',
      resolve('samples/night-signal.mp4'),
      '-i',
      'mixes.mka',
      '-t',
      '6',
      '-map',
      '0:v:0',
      '-map',
      '1:a',
      '-c',
      'copy',
      '-f',
      'hls',
      '-hls_time',
      '2',
      '-hls_list_size',
      '0',
      '-var_stream_map',
      'v:0 a:0 a:1',
      'role-%v.m3u8',
    ])
    const hls = 'application/vnd.apple.mpegurl'
    const serve = (file, type, data) =>
      routes.set('/roles/' + file, (_, res) =>
        res.writeHead(200, { 'Content-Type': type, 'Content-Length': data.length }).end(data),
      )
    for (const name of readdirSync(cwd)) {
      const type = name.endsWith('.m3u8')
        ? hls
        : name.endsWith('.ts')
          ? 'video/mp2t'
          : 'audio/x-matroska'
      serve(name, type, readFileSync(join(cwd, name)))
    }
    serve(
      'master.m3u8',
      hls,
      Buffer.from(
        [
          '#EXTM3U',
          '#EXT-X-VERSION:4',
          '#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="sound",LANGUAGE="en",NAME="A",DEFAULT=YES,AUTOSELECT=YES,URI="role-1.m3u8"',
          '#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="sound",LANGUAGE="en",NAME="B",AUTOSELECT=YES,CHARACTERISTICS="public.accessibility.describes-video",URI="role-2.m3u8"',
          '#EXT-X-STREAM-INF:BANDWIDTH=8000000,RESOLUTION=1920x1080,AUDIO="sound"',
          'role-0.m3u8',
          '',
        ].join('\n'),
      ),
    )
  } finally {
    rmSync(cwd, { force: true, recursive: true })
  }
}
