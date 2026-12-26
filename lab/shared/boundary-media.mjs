// An HLS stream that changes from H.264 to VP9 and back, for the tests of a codec change.
import { execFileSync } from 'node:child_process'
import { join } from 'node:path'
import { corpus } from './generate.mjs'

export function boundaryMedia(routes) {
  const types = []
  const add = (path, data) => routes.set('/' + path, (_, res) => res.end(data))
  const playlist = ['#EXTM3U', '#EXT-X-VERSION:7', '#EXT-X-TARGETDURATION:2']
  for (const [index, color] of ['red', 'lime', 'blue'].entries()) {
    const codec =
      index === 1
        ? ['-c:v', 'libvpx-vp9', '-deadline', 'realtime', '-cpu-used', '6']
        : ['-c:v', 'libx264', '-preset', 'veryfast', '-bf', '0']
    const data = execFileSync('ffmpeg', [
      '-v',
      'error',
      '-ss',
      String(2 * index),
      '-i',
      join(corpus().dir, 'mp4-h264-aac.mp4'),
      '-an',
      '-t',
      '2',
      '-vf',
      'drawbox=x=120:y=70:w=240:h=130:c=' + color + ':t=fill',
      ...codec,
      '-threads',
      '1',
      '-g',
      '48',
      '-pix_fmt',
      'yuv420p',
      '-movflags',
      '+empty_moov+default_base_moof+frag_keyframe',
      '-f',
      'mp4',
      '-',
    ])
    const cut = data.indexOf('moof') - 4
    if (cut <= 0) throw Error('Missing media fragment')
    const avc = data.indexOf('avcC') + 5
    if (index !== 1 && avc < 5) throw Error('Missing AVC configuration')
    types.push(
      'video/mp4; codecs="' +
        (index === 1 ? 'vp09.00.10.08' : 'avc1.' + data.subarray(avc, avc + 3).toString('hex')) +
        '"',
    )
    const name = 'boundary-' + index
    add(name + '.mp4', data.subarray(0, cut))
    add(name + '.m4s', data.subarray(cut))
    if (index) playlist.push('#EXT-X-DISCONTINUITY')
    playlist.push('#EXT-X-MAP:URI="' + name + '.mp4"', '#EXTINF:2,', name + '.m4s')
  }
  add('boundary.m3u8', [...playlist, '#EXT-X-ENDLIST', ''].join('\n'))
  return types
}
