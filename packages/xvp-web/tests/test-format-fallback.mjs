import assert from 'node:assert/strict'

// No encoded proprietary media. Offer only rejected declarations alongside
// real AVC/AAC, and verify that the rejected endpoints are never contacted.
// Keep a negative control even if the browser adds support for every profile.
export async function checkFormatFallback(page, media, serve, videoSet, audioSet) {
  const declarations = await page.evaluate(() => {
    const supported = (kind, codec) =>
      MediaSource.isTypeSupported(kind + '/mp4; codecs="' + codec + '"')
    const picture = ['av02.0000M', 'au02.004AH', 'xvp0'].filter((c) => !supported('video', c))
    const sound = ['ac-4.02.01.03', 'mhm1.0x0D', 'xvp1'].filter((c) => !supported('audio', c))
    const variants = [
      ...picture.map((c) => c + ',mp4a.40.2'),
      ...sound.map((c) => 'avc1.64000c,' + c),
    ].filter((c) => !supported('video', c))
    return { picture, sound, variants }
  })
  const { picture, sound, variants } = declarations
  assert.ok(picture.includes('xvp0') && sound.includes('xvp1') && variants.length)
  const unsupportedSet = (kind, codec) =>
    '<AdaptationSet contentType="' +
    kind +
    '"><Representation id="' +
    codec +
    '" codecs="' +
    codec +
    '" bandwidth="8000"><SegmentTemplate duration="2" timescale="1" initialization="absent-init.m4s" media="absent-$Number$.m4s"/></Representation></AdaptationSet>'
  const badV = picture.map((c) => unsupportedSet('video', c)).join('')
  const badA = sound.map((c) => unsupportedSet('audio', c)).join('')
  const mpd = (v, a) =>
    '<MPD mediaPresentationDuration="PT6S"><Period>' +
    badV +
    (v ? '<AdaptationSet contentType="video">' + videoSet + '</AdaptationSet>' : '') +
    badA +
    (a ? audioSet : '') +
    '</Period></MPD>'
  const hls = (fallback) =>
    [
      '#EXTM3U',
      '#EXT-X-VERSION:7',
      ...variants.flatMap((c, i) => [
        '#EXT-X-STREAM-INF:BANDWIDTH=160000,CODECS="' + c + '"',
        'absent-' + i + '.m3u8',
      ]),
      ...(fallback
        ? [
            '#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="sound",NAME="A",DEFAULT=YES,AUTOSELECT=YES,URI="role-1.m3u8"',
            '#EXT-X-STREAM-INF:BANDWIDTH=248000,AUDIO="sound",CODECS="avc1.64000c,mp4a.40.2"',
            'role-video.m3u8',
          ]
        : []),
    ].join('\n')
  const start = media.requests.length
  for (const [path, text] of [
    ['no-video.mpd', mpd(false, true)],
    ['no-audio.mpd', mpd(true, false)],
    ['no-playable.m3u8', hls(false)],
  ]) {
    serve(path, text)
    const from = media.requests.length
    const status = await page.evaluate(
      async (url) => {
        const p = window.player
        const rejected = await p.open(url).then(
          () => false,
          () => true,
        )
        return [rejected, p.playback.state, p.playback.retries, p.playback.message]
      },
      media.url + '/' + path,
    )
    assert.deepEqual(status.slice(0, 3), [true, 'error', 0])
    assert.match(status[3], /^This device cannot decode (video|audio)\/mp4; codecs=/)
    assert.deepEqual(
      media.requests.slice(from).map((r) => r.path),
      ['/' + path],
    )
  }
  for (const [path, text] of [
    ['supported.mpd', mpd(true, true)],
    ['supported.m3u8', hls(true)],
  ]) {
    serve(path, text)
    const from = media.requests.length
    await page.evaluate((url) => window.player.open(url), media.url + '/' + path)
    await page.locator('#play').click()
    await page.waitForFunction(
      () => {
        const p = window.player.playback
        const video = document.querySelector('video')
        const meter = video.muted ? window.meter : window.videoMeter(video)
        if (!meter || p.currentTime < 0.5 || p.presented < 5) return false
        const data = new Float32Array(meter.frequencyBinCount)
        meter.getFloatFrequencyData(data)
        const db = Math.max(...data)
        const hz = (data.indexOf(db) * meter.context.sampleRate) / meter.fftSize
        return db > -50 && Math.abs(hz - 750) <= meter.context.sampleRate / meter.fftSize
      },
      null,
      { timeout: 5000 },
    )
    const stats = await page.evaluate(() => {
      const p = window.player
      p.pause()
      return [
        p.playback.retries,
        p.tracks.list.filter((t) => t.kind === 'audio').length,
        p.tracks.list.filter((t) => t.kind === 'video').length,
      ]
    })
    assert.deepEqual(stats, [0, 1, 1])
    const paths = media.requests.slice(from).map((r) => r.path)
    for (const required of ['/tone-1-1.m4s', '/abr-0-1.m4s']) assert.ok(paths.includes(required))
  }
  assert.ok(!media.requests.slice(start).some((r) => r.path.startsWith('/absent-')))
  console.log(
    'Passed declared format rejection and AVC / 750 Hz AAC fallback',
    JSON.stringify({ picture, sound, variants }),
  )
}
