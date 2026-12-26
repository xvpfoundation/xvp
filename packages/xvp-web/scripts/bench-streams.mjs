// Run each workload in a fresh WASM instance. Stop at the first request for media,
// to measure how long the engine takes to read a manifest and to decide.
import { readFile } from 'node:fs/promises'
import { performance } from 'node:perf_hooks'

const binary = await readFile('packages/xvp-web/generated/xvp_bg.wasm')
const labelled = (attributes) =>
  '<MPD mediaPresentationDuration="PT16002S"><Period>' +
  '<AdaptationSet mimeType="video/mp4" codecs="avc1.42E01E"><SegmentTemplate duration="2" media="video-$Number$.m4s"/><Representation/></AdaptationSet>' +
  '<AdaptationSet mimeType="text/vtt">' +
  attributes +
  '<Representation/>'.repeat(256) +
  '</AdaptationSet></Period></MPD>'
const workloads = {
  dash:
    '<MPD mediaPresentationDuration="PT12000S"><Period><AdaptationSet mimeType="video/mp4" codecs="avc1.640015"><SegmentTemplate duration="2" initialization="init-$RepresentationID$.mp4" media="media/$RepresentationID$/$Number%05d$.m4s"/>' +
    [1, 2, 3, 4]
      .map((id) => '<Representation id="' + id + '" bandwidth="' + id * 500000 + '"/>')
      .join('') +
    '</AdaptationSet></Period></MPD>',
  hls:
    '#EXTM3U\n#EXT-X-TARGETDURATION:2\n' +
    Array.from({ length: 10000 }, (_, i) => '#EXTINF:2,\nsegment-' + i + '.ts\n').join('') +
    '#EXT-X-ENDLIST',
  // Inherited metadata should be read once. These stress the valid and
  // invalid paths separately. Neither may delay video with network reads.
  'dash-padded-label': labelled(
    '<Label>English' + ' '.repeat(512 * 1024) + '</Label><BaseURL>caption.vtt</BaseURL>',
  ),
  'dash-invalid-list': labelled(
    '<SegmentList duration="2">' +
      '<SegmentURL media="a.vtt"/>'.repeat(8000) +
      '<SegmentURL media=""/></SegmentList>',
  ),
}
for (const [name, text] of Object.entries(workloads)) {
  const { default: init, StreamEngine } = await import('../generated/xvp.js?bench=' + name)
  const { memory } = await init({ module_or_path: binary })
  const bytes = new TextEncoder().encode(text)
  let published = 0
  let loaded = false
  let manifest
  const ignore = () => {}
  const host = new Proxy(
    {
      now: () => 0,
      supported: () => true,
      read: (id) => (manifest = id),
      load(_id, _kind, _address, _first, _limit, media) {
        media.free()
        loaded = true
      },
      subtitle: () => published++,
      fail(_code, message) {
        throw Error(message)
      },
    },
    { get: (known, method) => known[method] ?? ignore },
  )
  const times = []
  const initial = memory.buffer.byteLength
  for (let i = 0; i < 35; i++) {
    published = 0
    loaded = false
    const start = performance.now()
    const engine = new StreamEngine(host)
    engine.open('https://media.test/manifest', 0)
    engine.body(manifest, bytes, 'https://media.test/manifest')
    if (!loaded) throw Error('No media requested')
    engine.free()
    if (i >= 5) times.push(performance.now() - start)
    if (published !== (name === 'dash-padded-label' ? 256 : 0))
      throw Error('Unexpected text menu in ' + name + ': ' + published)
  }
  times.sort((a, b) => a - b)
  console.log(name, {
    medianMs: +times[14].toFixed(3),
    p95Ms: +times[28].toFixed(3),
    growthKiB: (memory.buffer.byteLength - initial) / 1024,
  })
}
