import assert from 'node:assert/strict'
import { once } from 'node:events'
import { execFileSync } from 'node:child_process'

// Each half-second fragment has an independent random access point. The
// third fragment is bright. It exists only in the first completed parent.
function fragments() {
  const data = execFileSync('ffmpeg', [
    '-nostdin',
    '-v',
    'error',
    '-f',
    'lavfi',
    '-i',
    'testsrc2=size=160x96:rate=24:duration=6',
    '-f',
    'lavfi',
    '-i',
    'sine=frequency=750:sample_rate=48000:duration=6',
    '-vf',
    "drawbox=w=80:h=80:c=black:t=fill,drawbox=w=80:h=80:c=white:t=fill:enable='between(n,24,35)'",
    '-c:a',
    'aac',
    '-c:v',
    'libx264',
    '-threads',
    '2',
    '-bf',
    '0',
    '-g',
    '12',
    '-sc_threshold',
    '0',
    '-movflags',
    '+empty_moov+default_base_moof+frag_keyframe+skip_trailer',
    '-f',
    'mp4',
    'pipe:1',
  ])
  const starts = []
  for (let at = 0; at < data.length;) {
    const size = data.readUInt32BE(at)
    assert.ok(size >= 8 && at + size <= data.length)
    if (data.toString('ascii', at + 4, at + 8) === 'moof') starts.push(at)
    at += size
  }
  assert.equal(starts.length, 12)
  starts.push(data.length)
  return [
    data.subarray(0, starts[0]),
    ...starts.slice(0, -1).map((at, i) => data.subarray(at, starts[i + 1])),
  ]
}

function header() {
  return [
    '#EXTM3U',
    '#EXT-X-TARGETDURATION:2',
    '#EXT-X-MEDIA-SEQUENCE:42',
    '#EXT-X-PART-INF:PART-TARGET=0.5',
    '#EXT-X-SERVER-CONTROL:CAN-BLOCK-RELOAD=YES,PART-HOLD-BACK=1.5',
    '#EXT-X-MAP:URI="init.mp4"',
  ]
}

export function partsFixture() {
  const [init, ...parts] = fragments()
  const polls = [],
    objects = []
  const urls = new Map([
    ['init.mp4', init],
    ['0.m4s', parts[0]],
    ['1.m4s', parts[1]],
  ])
  for (let i = 0; i < 3; i++)
    urls.set('parent' + i + '.m4s', Buffer.concat(parts.slice(i * 4, i * 4 + 4)))
  let release
  const playing = new Promise((resolve) => {
    release = resolve
  })
  async function response(url) {
    const name = url.pathname.split('/').at(-1)
    if (name !== 'index.m3u8') {
      objects.push(name)
      const body = urls.get(name)
      return body ? { body, contentType: 'video/mp4' } : { status: 404 }
    }
    const query = url.searchParams
    polls.push([query.get('stream'), query.get('_HLS_msn'), query.get('_HLS_part')])
    if (polls.length === 2) await playing
    const lines = header()
    if (polls.length < 3) {
      // A stale cache briefly returns a shorter snapshot of the same sequence.
      for (let i = 0; i < (polls.length === 1 ? 2 : 1); i++)
        lines.push('#EXT-X-PART:DURATION=0.5,INDEPENDENT=YES,URI="' + i + '.m4s"')
      lines.push('#EXT-X-PRELOAD-HINT:TYPE=PART,URI="not-ready.m4s"')
    } else {
      for (let i = 0; i < 3; i++) lines.push('#EXTINF:2,', 'parent' + i + '.m4s')
      lines.push('#EXT-X-ENDLIST')
    }
    return { body: lines.join('\n') + '\n', contentType: 'application/vnd.apple.mpegurl' }
  }
  function validate() {
    assert.deepEqual(polls, [
      ['main', null, null],
      ['main', '42', '2'],
      ['main', '42', '2'],
    ])
    assert.deepEqual(objects, [
      'init.mp4',
      '0.m4s',
      '1.m4s',
      'parent0.m4s',
      'parent1.m4s',
      'parent2.m4s',
    ])
  }
  return { urls, init, parts, polls, objects, response, release, validate }
}

export async function checkParts(page) {
  const { urls, init, parts, polls, objects, response, release, validate } = partsFixture()
  await page.route('**/parts-case/**', async (route) =>
    route.fulfill(await response(new URL(route.request().url()))),
  )
  try {
    await page.evaluate(async () => {
      const append = SourceBuffer.prototype.appendBuffer
      window.appends = []
      SourceBuffer.prototype.appendBuffer = function (bytes) {
        window.appends.push(bytes.byteLength)
        return append.call(this, bytes)
      }
      const start = AudioBufferSourceNode.prototype.start
      window.blocks = []
      AudioBufferSourceNode.prototype.start = function (at, trim = 0, ...rest) {
        if (this.buffer) {
          const samples = this.buffer.getChannelData(0)
          let peak = 0,
            crossings = 0
          for (let i = 1; i < samples.length; i++) {
            peak = Math.max(peak, Math.abs(samples[i]))
            if (samples[i - 1] < 0 && samples[i] >= 0) crossings++
          }
          window.blocks.push([
            at,
            (this.buffer.duration - trim) / this.playbackRate.value,
            peak,
            crossings / this.buffer.duration,
          ])
        }
        return start.call(this, at, trim, ...rest)
      }
      window.player.volume = 0
      await window.player.open(new URL('/parts-case/index.m3u8?stream=main', location.href).href, {
        protocol: 'hls',
      })
    })
    await page.waitForFunction(
      () => window.player.playback.live && document.querySelector('video')?.readyState >= 2,
      null,
      { timeout: 5000 },
    )
    await page.click('#play')
    await page.waitForFunction(() => document.querySelector('video').currentTime > 0.1, null, {
      timeout: 4000,
    })
    assert.equal(polls.length, 2)
  } finally {
    release()
  }
  await page.waitForFunction(
    () => {
      const ranges = document.querySelector('video')?.buffered
      return (
        window.player.playback.state === 'error' ||
        (ranges?.length && ranges.end(ranges.length - 1) > 5.99 && !window.player.playback.live)
      )
    },
    null,
    { timeout: 8000 },
  )
  const ranges = await page.evaluate(() => {
    const v = document.querySelector('video')
    return Array.from({ length: v.buffered.length }, (_, i) => [
      v.buffered.start(i),
      v.buffered.end(i),
    ])
  })
  console.log('LL-HLS parent recovery', JSON.stringify({ polls, objects, ranges }))
  validate()
  assert.equal(ranges.length, 1)
  assert.equal(ranges[0][0], 0)
  // The muxed clip includes one AAC packet of encoder priming.
  assert.ok(Math.abs(ranges[0][1] - (6 + 1024 / 48000)) < 0.001)
  // A fragment goes to the decoder while it arrives, in as many pieces as the
  // browser delivers. Compare where each one ends.
  const ends = (sizes) => sizes.map((_, i) => sizes.slice(0, i + 1).reduce((a, b) => a + b))
  const expected = ends([
    init.length,
    parts[0].length,
    parts[1].length,
    parts[2].length + parts[3].length,
    urls.get('parent1.m4s').length,
    urls.get('parent2.m4s').length,
  ])
  const appended = ends(await page.evaluate(() => window.appends))
  assert.deepEqual(
    appended.filter((end) => expected.includes(end)),
    expected,
  )
  assert.equal(appended.at(-1), expected.at(-1))
  await page.waitForFunction(() => document.querySelector('video').currentTime > 1.1, null, {
    timeout: 4000,
  })
  const white = await page.evaluate(() => {
    const ctx = new OffscreenCanvas(160, 96).getContext('2d')
    const video = document.querySelector('video')
    ctx.drawImage(video, 0, 0)
    return [video.currentTime, ctx.getImageData(32, 32, 1, 1).data[0]]
  })
  assert.ok(white[0] < 1.5 && white[1] > 220, JSON.stringify(white))
  await page.waitForFunction(() => document.querySelector('video').currentTime > 2.2, null, {
    timeout: 4000,
  })
  if (page.context().browser().browserType().name() === 'webkit') {
    const blocks = await page.evaluate(() => window.blocks)
    assert.ok(
      blocks.filter(([, , peak, hz]) => peak > 0.07 && Math.abs(hz - 750) < 60).length >= 90,
      'Missing scheduled WebKit tone',
    )
    const differences = blocks.slice(1).map(([at], i) => at - blocks[i][0] - blocks[i][1])
    const gap = Math.max(...differences),
      overlap = -Math.min(...differences)
    console.log('LL-HLS WebKit audio', { blocks: blocks.length, gap, overlap })
    assert.ok(Math.max(gap, overlap) <= 1 / 48000, 'Noncontiguous AAC schedule')
  }
  await page.evaluate(() => window.player.shutdown())
  console.log('Passed LL-HLS stale reload, parent recovery, picture and live-to-finite playback')
}

// Observe the TCP disconnect at the origin. A rejected page promise by
// itself cannot establish that the long poll stopped consuming resources.
export async function checkBlockedParts(page, media) {
  const [init, first, second] = fragments()
  const directory = '/held-parts/'
  const held = new Set()
  const polls = []
  const playlist = [
    ...header(),
    '#EXT-X-PART:DURATION=0.5,INDEPENDENT=YES,URI="0.m4s"',
    '#EXT-X-PART:DURATION=0.5,INDEPENDENT=YES,URI="1.m4s"',
    '',
  ].join('\n')
  for (const [file, body] of [
    ['init.mp4', init],
    ['0.m4s', first],
    ['1.m4s', second],
  ])
    media.routes.set(directory + file, (_, res) =>
      res.writeHead(200, { 'Content-Type': 'video/mp4' }).end(body),
    )
  media.routes.set(directory + 'live.m3u8', (req, res) => {
    const params = new URL(req.url, media.url).searchParams
    res.setHeader('Content-Type', 'application/vnd.apple.mpegurl')
    if (!params.has('_HLS_msn')) return res.end(playlist)
    polls.push([params.get('test'), params.get('_HLS_msn'), params.get('_HLS_part')])
    held.add(res)
    res.once('close', () => held.delete(res))
    if (params.get('test') === 'body') res.write('#EXTM3U\n')
  })
  try {
    const open = (test) =>
      page.evaluate(
        async (url) => {
          window.player.volume = 0
          await window.player.open(url, { protocol: 'hls' })
        },
        media.url + directory + 'live.m3u8?test=' + test,
      )
    await open('headers')
    for (const test of ['headers', 'body']) {
      await page.click('#play')
      await page.waitForFunction(
        () => window.player.playback.live && document.querySelector('video')?.currentTime > 0.1,
        null,
        { timeout: 4000 },
      )
      assert.equal(held.size, 1)
      const pending = [...held][0]
      const start = performance.now()
      const closed = once(pending, 'close', { signal: AbortSignal.timeout(2000) }).then(
        () => performance.now() - start,
      )
      const [elapsed] = await Promise.all([
        closed,
        test === 'headers' ? open('body') : page.evaluate(() => window.player.shutdown()),
      ])
      console.log('LL-HLS closed', test, Math.round(elapsed), 'ms')
    }
    assert.equal(held.size, 0)
    assert.deepEqual(polls, [
      ['headers', '42', '2'],
      ['body', '42', '2'],
    ])
    console.log('Passed LL-HLS replacement and shutdown during blocking reload')
  } finally {
    for (const res of held) res.destroy()
    for (const name of ['init.mp4', '0.m4s', '1.m4s', 'live.m3u8'])
      media.routes.delete(directory + name)
  }
}
