import { execFileSync } from 'node:child_process'
import { createServer } from 'node:http'
import { boundaryMedia } from '../shared/boundary-media.mjs'

// The same H.264 / VP9 / H.264 pictures used by the browser HLS test.
// Reset both local clocks on each period. A continuous 750 Hz PCM tone
// completes exactly 1500 cycles in each two-second ALAC segment.
const routes = new Map()
const codecs = boundaryMedia(routes)
const audio = execFileSync('ffmpeg', [
  '-v',
  'error',
  '-f',
  'lavfi',
  '-i',
  'sine=frequency=750:sample_rate=48000:duration=2',
  '-c:a',
  'alac',
  '-movflags',
  '+empty_moov+default_base_moof+frag_keyframe',
  '-f',
  'mp4',
  '-',
])
const cut = audio.indexOf('moof') - 4
if (cut <= 0) throw Error('Missing audio fragment')
routes.set('/audio.mp4', (_, res) => res.end(audio.subarray(0, cut)))
routes.set('/audio.m4s', (_, res) => res.end(audio.subarray(cut)))
const track = (name, kind, codec) => `<AdaptationSet contentType="${kind}">
  <Representation id="${name}" mimeType="${kind}/mp4" codecs="${codec}" bandwidth="700000">
    <SegmentList timescale="1" duration="2">
      <Initialization sourceURL="${name}.mp4"/><SegmentURL media="${name}.m4s"/>
    </SegmentList>
  </Representation>
</AdaptationSet>`
const periods = codecs.map(
  (type, i) => `<Period start="PT${i * 2}S" duration="PT2S">
  ${track('boundary-' + i, 'video', type.split('"')[1])}
  ${track('audio', 'audio', 'alac')}
</Period>`,
)
routes.set('/boundary.mpd', (_, res) =>
  res.end(`<MPD mediaPresentationDuration="PT6S">${periods.join('')}</MPD>`),
)
const server = createServer((req, res) => {
  const route = routes.get(req.url)
  if (
    req.method !== 'GET' ||
    !route ||
    req.headers.host !== '127.0.0.1:' + server.address().port ||
    req.headers.origin ||
    req.headers.authorization ||
    req.headers.cookie
  )
    return res.writeHead(403).end()
  res.setHeader('Cache-Control', 'no-store')
  console.log(req.url)
  route(req, res)
})
server.listen(0, '127.0.0.1', () =>
  console.log('TEST_RUNNER_XVP_BOUNDARY_PORT=' + server.address().port),
)
