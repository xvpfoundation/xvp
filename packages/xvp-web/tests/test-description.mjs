import { checkFormatFallback } from './test-format-fallback.mjs'
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs'
import { join } from 'node:path'
import { tmpdir } from 'node:os'
import { instrument } from '../../../lab/web/probe.mjs'

// Two mixes in the same language. Neither the name nor the bitrate identifies
// the described mix. Measure the actual decoded signal before a muted sink.
export function descriptionSuite(media, dir) {
  function serve(path, bytes) {
    media.routes.set('/' + path, (_, res) => res.end(bytes))
  }
  let fallback
  const temp = mkdtempSync(join(tmpdir(), 'xvp-role-'))
  try {
    execFileSync(
      'ffmpeg',
      [
        '-v',
        'error',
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
        '-ac',
        '2',
        '-b:a',
        '128k',
        '-f',
        'dash',
        '-seg_duration',
        '2',
        '-adaptation_sets',
        'id=0,streams=0 id=1,streams=1',
        '-init_seg_name',
        'tone-$RepresentationID$-init.m4s',
        '-media_seg_name',
        'tone-$RepresentationID$-$Number$.m4s',
        'tones.mpd',
      ],
      { cwd: temp, timeout: 10000 },
    )
    const mpd = readFileSync(join(temp, 'tones.mpd'), 'utf8')
    const audio = mpd.match(/<AdaptationSet [^>]+>[\s\S]*?<\/AdaptationSet>/g)
    assert.equal(audio?.length, 2)
    const role = '<Role schemeIdUri="urn:mpeg:dash:role:2011" value="description"/>'
    const sets = audio.map((set, index) =>
      set.replace(
        /<AdaptationSet [^>]+>/,
        '<AdaptationSet contentType="audio" lang="en">' +
          (index ? role : '<Role schemeIdUri="other" value="description"/>'),
      ),
    )
    const video = readFileSync(join(dir, 'ladder.mpd'), 'utf8')
      .match(/<Representation id="0"[\s\S]*?<\/Representation>/)[0]
      .replace('id="0"', 'id="picture"')
      .replaceAll('$RepresentationID$', '0')
    fallback = (page) => checkFormatFallback(page, media, serve, video, sets[1])
    serve(
      'role.mpd',
      '<MPD mediaPresentationDuration="PT6S"><Period><AdaptationSet contentType="video">' +
        video +
        '</AdaptationSet>' +
        sets.join('') +
        '</Period></MPD>',
    )
    for (const name of readdirSync(temp))
      if (name.endsWith('.m4s')) serve(name, readFileSync(join(temp, name)))
    for (const index of [0, 1]) {
      const intervals = []
      for (const [, d, r] of audio[index].matchAll(/<S [^>]*d="(\d+)"(?: r="(\d+)")?/g))
        intervals.push(...Array(1 + Number(r ?? 0)).fill(Number(d) / 48000))
      assert.ok(Math.abs(intervals.reduce((a, b) => a + b) - 6) < 0.05)
      const list = (prefix, seconds) =>
        [
          '#EXTM3U',
          '#EXT-X-VERSION:7',
          '#EXT-X-TARGETDURATION:2',
          '#EXT-X-MAP:URI="' + prefix + '-init.m4s"',
          ...seconds.flatMap((n, i) => ['#EXTINF:' + n + ',', prefix + '-' + (i + 1) + '.m4s']),
          '#EXT-X-ENDLIST',
        ].join('\n')
      serve('role-' + index + '.m3u8', list('tone-' + index, intervals))
      if (!index) serve('role-video.m3u8', list('abr-0', [2, 2, 2]))
    }
    serve(
      'role.m3u8',
      [
        '#EXTM3U',
        '#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="sound",LANGUAGE="en",NAME="A",DEFAULT=YES,AUTOSELECT=YES,URI="role-0.m3u8",CHARACTERISTICS="public.accessibility.describes-video-other"',
        '#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="sound",LANGUAGE="en",NAME="B",URI="role-1.m3u8",CHARACTERISTICS="example.test,public.accessibility.describes-video"',
        '#EXT-X-STREAM-INF:BANDWIDTH=248000,AUDIO="sound"',
        'role-video.m3u8',
      ].join('\n'),
    )
  } finally {
    rmSync(temp, { recursive: true, force: true })
  }
  return async (page) => {
    await page.evaluate(instrument)
    await fallback(page)
    for (const ext of ['mpd', 'm3u8']) {
      const start = media.requests.length
      await page.evaluate(
        async (url) => {
          const p = window.player
          const adaptive = { audioLanguage: 'en-GB', audioDescription: true }
          await p.queue.replace([{ source: url, options: { adaptive } }])
          adaptive.audioDescription = false
          await p.queue.goTo(0)
          const rows = p.tracks.list.filter((t) => t.kind === 'audio')
          if (
            rows.length !== 2 ||
            rows[0].description !== false ||
            rows[1].description !== true ||
            !rows[1].selected ||
            rows[1].pinned
          )
            throw Error('Wrong initial role ' + JSON.stringify(rows))
          const rejected = await p.open(url, { adaptive: { audioDescription: 1 } }).then(
            () => false,
            (e) => e.name === 'TypeError',
          )
          if (!rejected || !p.tracks.list.some((t) => t.description && t.selected))
            throw Error('Invalid role retired the source')
        },
        media.url + '/role.' + ext,
      )
      assert.ok(media.requests.slice(start).some((r) => r.path === '/tone-1-1.m4s'))
      assert.ok(!media.requests.slice(start).some((r) => r.path.startsWith('/tone-0-')))
      await page.locator('#play').click()
      let loaded
      for (const [choice, at, frequency] of [
        [1, 0.5, 750],
        [0, 2.5, 375],
        [null, 4.5, 750],
      ]) {
        if (at > 1) {
          // Another language must not cost the picture that is loaded.
          if (!loaded) {
            await page.waitForFunction(() => window.player.buffered.at(-1)?.end > 5.8, null, {
              timeout: 5000,
            })
            loaded = media.requests.length
          }
          await page.evaluate(
            async ({ index, time }) => {
              const p = window.player
              await p.tracks.select('audio', index)
              p.seek(time - 0.45)
            },
            { index: choice, time: at },
          )
        }
        await page.waitForFunction(
          ({ index, time }) => {
            const p = window.player
            return (
              p.playback.currentTime >= time &&
              p.playback.presented > 0 &&
              p.tracks.list.some(
                (t) =>
                  t.kind === 'audio' &&
                  t.selected &&
                  t.index === (index ?? 1) &&
                  t.pinned === (index === 0),
              )
            )
          },
          { index: choice, time: at },
          { timeout: 5000 },
        )
        const [want, other] = await page.evaluate((f) => {
          const v = document.querySelector('video')
          const meter = v.muted ? window.meter : window.videoMeter(v)
          const data = new Float32Array(meter.fftSize)
          meter.getFloatTimeDomainData(data)
          return [f, 1125 - f].map((hz) => {
            let x = 0,
              y = 0
            data.forEach((s, i) => {
              const a = (2 * Math.PI * i * hz) / meter.context.sampleRate
              x += s * Math.cos(a)
              y += s * Math.sin(a)
            })
            return (2 * Math.hypot(x, y)) / data.length
          })
        }, frequency)
        assert.ok(want > 0.025 && other < 0.008, [ext, choice, frequency, want, other].join(' '))
      }
      const again = media.requests.slice(loaded).filter((r) => r.path.startsWith('/abr-'))
      const managed = await page.evaluate(() => document.querySelector('video').muted)
      if (!managed) assert.deepEqual(again, [], 'The picture loaded again')
      await page.evaluate(() => window.player.pause())
      console.log('Passed same-language description, ordinary mix and reset', ext, '750/375/750 Hz')
    }
  }
}
