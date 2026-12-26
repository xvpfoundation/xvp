import { execFileSync } from 'node:child_process'
import assert from 'node:assert/strict'
import { hdrPair } from './hdr-plus.mjs'
import { hdrFixture } from './test-hdr.mjs'

// A real Main 10 base layer with ST 2094-40 metadata. Only the base
// codec may participate in MSE admission. The supplemental brand is a hint.
export function hdrPlaylist(media) {
  const [, dynamic] = hdrPair(hdrFixture('smpte2084', true))
  const data = execFileSync(
    'ffmpeg',
    [
      '-v',
      'error',
      '-i',
      '-',
      '-c',
      'copy',
      '-movflags',
      'empty_moov+frag_keyframe+default_base_moof',
      '-tag:v',
      'hvc1',
      '-f',
      'mp4',
      '-',
    ],
    { input: dynamic, timeout: 10000 },
  )
  const fragments = []
  for (let offset = 0; offset < data.length;) {
    const size = data.readUInt32BE(offset)
    assert.ok(size >= 8 && size <= data.length - offset)
    if (data.toString('ascii', offset + 4, offset + 8) === 'moof') fragments.push(offset)
    offset += size
  }
  assert.equal(fragments.length, 2)
  const [start, next] = fragments
  const frames = JSON.parse(
    execFileSync('ffprobe', ['-v', 'error', '-show_frames', '-of', 'json', '-'], {
      input: data,
      timeout: 10000,
    }),
  ).frames
  assert.equal(frames.length, 24)
  frames.forEach((f, i) =>
    assert.ok(
      f.side_data_list.some((m) => m.knee_point_y === (i < 12 ? '1536/4095' : '2048/4095')),
    ),
  )
  const codec = 'hvc1.2.4.L30.90'
  const route = (path, body) => media.routes.set('/hdr-' + path, (_, res) => res.end(body))
  route('init.mp4', data.subarray(0, start))
  route('file.mp4', data)
  route('a.m4s', data.subarray(start, next))
  route('b.m4s', data.subarray(next))
  route(
    'video.m3u8',
    [
      '#EXTM3U',
      '#EXT-X-VERSION:7',
      '#EXT-X-TARGETDURATION:1',
      '#EXT-X-MAP:URI="hdr-init.mp4"',
      '#EXTINF:1,',
      'hdr-a.m4s',
      '#EXTINF:1,',
      'hdr-b.m4s',
      '#EXT-X-ENDLIST',
      '',
    ].join('\n'),
  )
  route(
    'master.m3u8',
    [
      '#EXTM3U',
      '#EXT-X-VERSION:12',
      '#EXT-X-STREAM-INF:BANDWIDTH=200000,RESOLUTION=256x96,VIDEO-RANGE=PQ,CODECS="' +
        codec +
        '",SUPPLEMENTAL-CODECS="' +
        codec +
        '/cdm4"',
      'hdr-video.m3u8',
      '',
    ].join('\n'),
  )
  return async (page) => {
    const report = await page.evaluate(
      async ({ url, code }) => {
        const p = window.player
        p.volume = 0
        await p.open(url, { protocol: 'hls' })
        const video = document.querySelector('video')
        const [row] = p.tracks.list
        const canvas = document.createElement('canvas')
        const ctx = canvas.getContext('2d', { willReadFrequently: true })
        const read = () => {
          ctx.clearRect(0, 0, 256, 96)
          ctx.drawImage(video, 0, 0)
          return Array.from(ctx.getImageData(16, 48, 1, 1).data)
        }
        const before = read()
        p.play()
        const startedAt = performance.now()
        while (video.currentTime < 1.25) {
          if (performance.now() - startedAt > 5000)
            throw Error('HDR motion stalled ' + p.playback.state)
          await new Promise((resolve) => setTimeout(resolve, 10))
        }
        p.pause()
        const after = read()
        if (
          before[3] !== 255 ||
          after[3] !== 255 ||
          before[0] > 20 ||
          after[0] <= 20 ||
          p.playback.retries
        )
          throw Error('HDR picture ' + JSON.stringify([before, after]))
        if (
          row?.videoRange !== 'PQ' ||
          row.variantCodecs?.join() !== code ||
          row.supplementalCodecs?.join() !== code + '/cdm4' ||
          !row.selected ||
          !Object.isFrozen(row.variantCodecs) ||
          !Object.isFrozen(row.supplementalCodecs)
        )
          throw Error('HLS declarations ' + JSON.stringify(row))
        await p.open(
          new Blob([await (await fetch(url.replace('master.m3u8', 'file.mp4'))).arrayBuffer()], {
            type: 'video/mp4',
          }),
          { protocol: 'file', output: 'browser' },
        )
        if (p.tracks.list.some((t) => t.videoRange || t.variantCodecs || t.supplementalCodecs))
          throw Error('Leaked variant hints')
        return { before, after }
      },
      { url: media.url + '/hdr-master.m3u8', code: codec },
    )
    console.log('Passed HLS PQ with supplemental cdm4 and base codec', report)
  }
}
