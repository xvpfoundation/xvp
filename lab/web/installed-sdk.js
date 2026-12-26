import { inspectFormats } from '/bench/format-probe.js'
import { inspectHdrRoute, dynamicDifference } from '/bench/video-output-probe.js'
import { preparePrograms, verifyJoin, stopSamples } from '/bench/sequence-probe.js'
import { installMeters, spatialTones } from '/bench/tone-probe.js'
import {
  sdkVersion,
  queryVideoOutput,
  queryAudioOutput,
  prepareAudioSequence,
  controlLabels,
  createPlayer,
  decodeFile,
  openDownloads,
  clearViewingHistory,
} from '/bench/index.js'

// Execute in the real browser on loopback. Never send provider errors,
// playback sources, pixels, bookmark contents or page state to the server.
export async function run(token, version, checks) {
  const title = '/media/mp4-h264-aac.mp4'
  const stage = document.querySelector('main')
  const button = document.querySelector('button')
  const label = document.querySelector('[role=status]')
  const post = async (data) => {
    const response = await fetch('/installed', {
      method: 'POST',
      headers: { 'X-XVP-Run': token },
      body: JSON.stringify(data),
    })
    if (!response.ok) throw Error('Report rejected')
  }
  const finishMeterSetup = installMeters()
  const p = await createPlayer(stage)
  p.volume = 0
  const frame = () => {
    const source = stage.querySelector('video') ?? stage.querySelector('canvas')
    const canvas = document.createElement('canvas')
    canvas.width = 64
    canvas.height = 36
    canvas.getContext('2d').drawImage(source, 0, 0, 64, 36)
    return canvas.toDataURL()
  }
  function check(condition, detail) {
    if (!condition) throw new Failure(detail)
  }
  class Failure extends Error {}
  async function until(condition, detail) {
    const start = performance.now()
    while (!condition(p.playback)) {
      check(p.playback.state !== 'error', 'Playback error')
      check(performance.now() - start < 7000, detail)
      await new Promise((resolve) => setTimeout(resolve, 25))
    }
  }
  async function motion() {
    const initial = frame()
    const start = p.playback.currentTime
    p.play()
    await until((s) => s.currentTime > start + 0.45 && s.state === 'playing', 'Playback stalled')
    check(initial !== frame(), 'Picture stayed still')
    check(p.playback.retries === 0, 'Unexpected reconnect')
  }
  const seeked = (t) =>
    until(
      (s) =>
        s.state === 'paused' &&
        Math.abs(s.currentTime - t) < 0.02 &&
        !stage.querySelector('video')?.seeking,
      'Seek timeout',
    )
  const stampCanvas = document.createElement('canvas')
  stampCanvas.width = 100
  stampCanvas.height = 50
  const stampContext = stampCanvas.getContext('2d', { willReadFrequently: true })
  const stamp = () => {
    stampContext.drawImage(stage.querySelector('canvas'), 0, 0, 100, 50)
    const data = stampContext.getImageData(0, 0, 100, 50).data
    let bits = 0
    for (let i = 0; i < 5; i++) if (data[4 * (202 + 5 * i)] > 128) bits |= 1 << i
    return bits / 4
  }
  function pixel(canvas, x, y, target, tolerance = 12) {
    const actual = canvas.getContext('2d').getImageData(x, y, 1, 1).data
    check(
      target.every((n, i) => Math.abs(n - actual[i]) <= tolerance),
      'Quadrant ' + [x, y].join(' ') + ' measured ' + Array.from(actual).slice(0, 3).join(' '),
    )
  }
  async function openGrid(path) {
    const body = await (await fetch(path)).blob()
    await p.open(new File([body], path.slice(1), { type: body.type }), { protocol: 'file' })
    const canvas = stage.querySelector('canvas')
    pixel(canvas, 120, 60, [255, 0, 0])
    pixel(canvas, 360, 60, [0, 0, 255])
    pixel(canvas, 120, 180, [0, 255, 0])
    pixel(canvas, 360, 180, [255, 255, 255])
  }
  const profile = 'check-' + token
  async function hdrTrial(path, pq, dynamic = false) {
    const response = await fetch('/bench/' + path + '.mp4')
    const bytes = new Uint8Array(await response.arrayBuffer())
    const failed = []
    return inspectHdrRoute(
      p,
      queryVideoOutput,
      bytes,
      pq,
      (step) => failed.push(step),
      dynamic,
    ).catch(() => {
      throw new Failure(failed.join(' / ') || 'Route comparison')
    })
  }
  async function browserHdr(pq) {
    const { hints, bare, xvp } = await hdrTrial(pq ? 'native-smpte2084' : 'native-arib-std-b67', pq)
    const value = (hint) => (hint === undefined ? 'unknown' : hint ? 'yes' : 'no')
    return (
      'MP4 ' +
      value(hints.container) +
      ' / decode ' +
      value(hints.prediction?.supported) +
      ' / HDR video ' +
      value(hints.video.highDynamicRange) +
      ' / callbacks XVP ' +
      xvp.callbacks +
      ' plain ' +
      bare.callbacks
    )
  }
  const trials = {
    'Managed file': async () => {
      check(sdkVersion === version, 'Wrong package metadata')
      await motion()
      p.pause()
      p.seek(3.25)
      await seeked(3.25)
      return p.playback.decoder
    },
    'Format queries': async () => inspectFormats(queryAudioOutput, queryVideoOutput),
    'Software file': async () => {
      await p.open(title, { protocol: 'file', software: true })
      check(p.playback.decoder === 'FFmpeg · WASM', 'Missing software route')
      await motion()
      p.pause()
      return p.playback.decoder
    },
    'Localized controls': async () => {
      const labels = controlLabels('fr-CA')
      const action = document.createElement('button')
      action.lang = labels.language
      action.onclick = () => (p.playback.state === 'playing' ? p.pause() : p.play())
      const stop = p.subscribe((s) => {
        action.textContent = s.state === 'playing' ? labels.pause : labels.play
        action.ariaLabel = labels.surface(s.state === 'playing' ? 'pause' : 'play', false)
      })
      stage.after(action)
      try {
        await p.open(title, { protocol: 'file' })
        await motion()
        check(action.ariaLabel === 'Mettre en pause la vidéo', 'Wrong pause label')
        action.click()
        await until(
          (s) => s.state === 'paused' && action.textContent === 'Lire',
          'Missing play label',
        )
        check(action.ariaLabel === 'Lire la vidéo' && action.lang === 'fr', 'Wrong play label')
        return 'French play and pause labels'
      } finally {
        stop()
        action.remove()
      }
    },
    'Camera angles': async () => {
      const file = await (await fetch('/bench/angles.mp4')).blob()
      await p.open(file, { protocol: 'file' })
      const angles = p.tracks.list.filter((t) => t.kind === 'video')
      check(angles.length === 2 && angles[1].index === 2, 'Wrong angle catalog')
      p.seek(1.38)
      await p.tracks.select('video', 2)
      await seeked(1.38)
      const canvas = stage.querySelector('canvas')
      const side = () => {
        const [r, , b] = canvas
          .getContext('2d')
          .getImageData(canvas.width / 2, canvas.height / 2, 1, 1).data
        return canvas.width === 320 && r < 40 && b > 220
      }
      check(side() && stamp() === 1.25, 'Side image missing')
      await motion()
      check(side() && Math.abs(stamp() - p.playback.currentTime) < 0.35, 'Side image drift')
      await p.tracks.select('video', null)
      await until((s) => s.state === 'playing' && canvas.width === 480, 'Front angle timeout')
      p.pause()
      check(!side() && Math.abs(stamp() - p.playback.currentTime) < 0.35, 'Front image drift')
      return 'Two views and matching time stamps'
    },
    'External soundtrack': async () => {
      check(metered, 'Missing silent monitor')
      await p.open(title, { protocol: 'file' })
      await p.sound.setExternal(window.wave(2, [3, 1.5]))
      check(p.playback.externalAudio, 'Missing external reader')
      p.seek(1.75)
      await seeked(1.75)
      check(stamp() === 1.75, 'External audio moved picture')
      p.volume = 1
      try {
        p.play()
        await until((s) => s.currentTime > 1.85, 'Soundtrack did not play')
        await window.signal('other', [0, 0], [0, 1])
        check(Math.abs(stamp() - p.playback.currentTime) < 0.35, 'External image drift')
        p.pause()
        const at = p.playback.currentTime
        await p.sound.setExternal(null)
        await seeked(at)
        check(
          !p.playback.externalAudio && p.tracks.list.some((t) => t.kind === 'audio' && t.selected),
          'Missing original audio',
        )
        return 'Right channel tone and paused restoration'
      } finally {
        p.volume = 0
        p.pause()
      }
    },
    'Reverse playback': async () => {
      await p.open(title, { protocol: 'file' })
      p.seek(3.25)
      await seeked(3.25)
      let last = p.playback.presented,
        mismatch = false,
        frames = 0
      const stop = p.subscribe((s) => {
        if (!s.reversing || s.presented === last) return
        last = s.presented
        const n = 77 - frames++
        if (Math.abs(s.currentTime - n / 24) > 0.001 || stamp() !== Math.floor(n / 6) / 4)
          mismatch = true
      })
      try {
        check(await p.playReverse(), 'Interrupted reverse')
        await seeked(0)
        check(frames === 78 && !mismatch, 'Wrong reverse picture')
        return '78 reverse stamps and paused at zero'
      } finally {
        stop()
      }
    },
    'Join a running clock': async () => {
      const bytes = new Uint8Array(await (await fetch(title)).arrayBuffer())
      let release = 0,
        held = false
      await p.open(
        {
          size: bytes.length,
          async read(offset, count, signal) {
            if (release === undefined) release = performance.now() + 260
            const wait = release - performance.now()
            if (wait > 0) {
              held = true
              await new Promise((resolve) => setTimeout(resolve, wait))
            }
            signal.throwIfAborted()
            return bytes.subarray(offset, offset + count)
          },
        },
        // XVP's own reader already holds all of this short file and has nothing to wait for.
        { protocol: 'file', software: true },
      )
      const guest = p.sync.follow('local')
      const sample = {
        session: 'local',
        sequence: 1,
        duration: p.playback.duration,
        position: 1,
        rate: 1,
        playing: true,
      }
      const start = performance.now()
      release = undefined
      try {
        check(guest.apply(sample, 0)?.seek && !guest.apply(sample, 0), 'Sequence check failed')
        await until((s) => s.state === 'playing' && s.currentTime >= 1.6, 'Join timeout')
        const gap = 1000 + (performance.now() - start) - p.playback.currentTime * 1000
        check(held, 'The reader was not asked')
        check(Math.abs(gap) <= 200, 'Join gap ' + Math.round(gap) + ' ms')
        check(Math.abs(stamp() - p.playback.currentTime) < 0.35, 'Stale join picture')
        return '260 ms reader delay and ' + Math.round(gap) + ' ms gap'
      } finally {
        guest.stop()
        p.pause()
      }
    },
    'Quiet passage': async () => {
      check(metered, 'Missing silent monitor')
      await p.open(window.wave(2, [3, 1.5]), { protocol: 'file' })
      check(await p.sound.skipSilence(), 'Missed silence')
      await seeked(1.42)
      check(Math.abs(p.playback.currentTime - 1.42) < 0.00005, 'Wrong silence boundary')
      p.volume = 1
      try {
        p.play()
        await until((s) => s.currentTime > 1.6, 'Silence resume timeout')
        await window.signal('resume', [0, 0], [0, 1])
        return '1.42 s paused seek and right-only tone'
      } finally {
        p.volume = 0
        p.pause()
      }
    },
    'Channel mix': async () => {
      check(metered, 'Missing silent monitor')
      await p.open(window.wave(6), { protocol: 'file' })
      const left = [0.5, 0, 0.25, 0, 0.25, 0]
      const right = [0, 0.5, 0.25, 0, 0, 0.25]
      p.sound.setMix({ left, right })
      p.volume = 1
      try {
        p.play()
        await until((s) => s.currentTime > 0.15, 'Mix timeout')
        await window.signal('downmix', left, right)
        p.sound.setLevel({ peak: 0.25, gainDb: -6.0206 })
        await window.signal(
          'gain',
          left.map((x) => x / 2),
          right.map((x) => x / 2),
        )
        return 'Six tones downmixed and gain halved'
      } finally {
        p.volume = 0
        p.pause()
      }
    },
    'Spatial objects': async () => {
      check(metered, 'Missing silent monitor')
      await p.open(window.wave(6), { protocol: 'file' })
      p.volume = 1
      try {
        p.play()
        await until((s) => s.currentTime > 0.15, 'Spatial playback stalled')
        await spatialTones(p)
        return 'Position distance movement and binaural channels'
      } finally {
        p.volume = 0
        p.pause()
      }
    },
    'Sequence samples': async () => {
      check(metered, 'Missing silent monitor')
      p.volume = 1
      let step = 'prepare'
      try {
        await preparePrograms(p, prepareAudioSequence)
        const frames = []
        for (const i of [0, 1]) {
          step = 'open ' + i
          await p.queue.replace([{ source: window.programs[i].source, protocol: 'file' }])
          window.record = []
          step = 'play ' + i
          p.play()
          await until((s) => s.state === 'ended', 'Sequence timeout')
          await new Promise((resolve) => setTimeout(resolve, 80))
          step = 'verify ' + i
          frames.push(
            verifyJoin(i, (reason, ...values) => {
              // Only local synthetic sample offsets and levels. Never
              // forward an arbitrary exception to the report server.
              const details = values.map((value) => Number(value.toFixed(7))).join(' ')
              throw new Failure(['Sequence', i, reason, details].join(' '))
            }),
          )
        }
        return frames.join(' and ') + ' stereo frames'
      } catch (error) {
        if (error instanceof Failure) throw error
        throw new Failure('Sequence operation failed at ' + step)
      } finally {
        p.volume = 0
        p.pause()
        stopSamples()
        if (p.queue.index >= 0) p.queue.remove(p.queue.index)
      }
    },
    Pitch: async () => {
      check(metered, 'Missing silent monitor')
      await p.open(window.wave(2), { protocol: 'file' })
      p.playbackRate = 1.5
      p.volume = 1
      try {
        await seeked(0)
        p.play()
        await until((s) => s.currentTime > 0.15, 'Pitch stalled')
        await window.signal('preserve', [1, 0], [0, 1])
        p.sound.setPitch(-12)
        await until((s) => s.state === 'playing', 'Pitch change stalled')
        await window.signal('transpose', [1, 0], [0, 1], (i) => 187.5 * (i + 1))
        return 'Stereo preserved then shifted one octave down at 1.5x'
      } finally {
        p.pause()
        p.volume = 0
        p.playbackRate = 1
      }
    },
    'Raw decode': async () => {
      let frames = 0,
        samples = 0,
        peak = 0,
        previous
      await decodeFile(title, {
        start: 1.25,
        end: 2.25,
        onVideo(picture, time) {
          check(!previous?.codedWidth && picture.codedWidth > 0, 'Frame loan failed')
          check(time >= 1.25 && time < 2.25, 'Outside interval')
          previous = picture
          frames++
        },
        onAudio({ planes, sampleRate }) {
          check(sampleRate === 48000 && planes.length === 2, 'PCM layout')
          for (const data of planes) for (const n of data) peak = Math.max(peak, Math.abs(n))
          samples += planes[0].length
        },
      })
      check(frames === 24 && previous.codedWidth === 0, 'Picture count')
      check(samples === 48000 && peak > 0.001, 'Missing PCM')
      return '24 pictures and 48000 stereo sample frames'
    },
    'Picture processing': async () => {
      await p.open(title, { protocol: 'file' })
      const canvas = stage.querySelector('canvas')
      const pixels = () => canvas.getContext('2d').getImageData(0, 0, 1, 1).data.join(',')
      const red = '255,0,51,255'
      try {
        p.picture.setFilter((ctx) => {
          ctx.fillStyle = '#ff0033'
          ctx.fillRect(0, 0, 12, 12)
        })
        await Promise.resolve()
        check(pixels() === red, 'Missing filtered picture')
        await motion()
        p.pause()
        check(pixels() === red, 'Pause lost effect')
        await Promise.resolve()
        check(pixels() === red, 'Paused redraw lost effect')
      } finally {
        p.picture.setFilter(null)
      }
      check(pixels() !== red, 'Stale effect')
      return 'Filtered motion and pause'
    },
    'Broadcast captions': async () => {
      for (const path of ['/cc.m3u8', '/cc-mp4.m3u8']) {
        await p.open(path, { protocol: 'hls' })
        check(p.subtitles.list.length === 4, 'Missing service menu')
        p.seek(2.2)
        await seeked(2.2)
        for (const [id, line] of [
          ['CC1', 'Hello'],
          ['CC4', 'World'],
          ['SERVICE1', 'Bonjour'],
          ['SERVICE63', 'Salut!'],
        ]) {
          p.subtitles.selectService(id)
          await until(
            (s) =>
              s.activeCues[0]?.text === line &&
              stage.querySelector('[data-xvp-captions] span')?.innerText === line,
            'Missing ' + id,
          )
          check(p.playback.state === 'paused', 'Unexpected playback')
        }
        p.subtitles.selectService(null)
        await until((s) => !s.activeCues.length, 'Stale service')
      }
      return 'CC1 CC4 SERVICE1 SERVICE63 on TS and fMP4'
    },
    'Bitmap subtitles': async () => {
      await p.open(await (await fetch('/bench/bitmaps.mkv')).blob(), { protocol: 'file' })
      const image = () => stage.querySelector('[data-xvp-bitmap]')
      check(p.subtitles.list.length === 3, 'Missing bitmap tracks')
      p.subtitles.load('1\n00:00:00,500 --> 00:00:04,500\nSidecar\n')
      for (const track of p.subtitles.list) {
        p.seek(1.45)
        await seeked(1.45)
        p.subtitles.select(track.index)
        await until((s) => s.subtitleError || image(), 'No subtitle image')
        const bitmap = image()
        check(bitmap?.width === 120 && bitmap.height === 32, 'Unexpected bitmap size')
        const bytes = bitmap.getContext('2d').getImageData(0, 10, 120, 1).data
        check(
          bytes[60] > 240 &&
            bytes[61] > 240 &&
            bytes[62] > 240 &&
            bytes[63] === 255 &&
            bytes[243] === 0 &&
            bytes[400] > 230 &&
            bytes[401] < 25 &&
            bytes[402] < 25 &&
            bytes[403] === 255,
          'Incorrect subtitle pixels',
        )
        p.play()
        await until((s) => s.currentTime > 2.2, 'Bitmap playback stalled')
        p.pause()
        check(
          !image() && !p.playback.subtitleError && p.playback.activeCues[0]?.text === 'Sidecar',
          'Bitmap clear or sidecar failed',
        )
        p.subtitles.select(null)
      }
      return 'PGS DVD DVB colors transparency and clear'
    },
    'Styled subtitles': async () => {
      await p.open(await (await fetch('/bench/styled.mkv')).blob(), { protocol: 'file' })
      const aliases = () => [...document.fonts].filter((f) => f.family.includes('XvpSubtitle'))
      try {
        p.subtitles.select(p.subtitles.list[0].index)
        await until((s) => s.activeCues.length === 2, 'Missing ASS cues')
        check(
          !aliases().length && !p.playback.activeCues.some((c) => c.appearance),
          'Unexpected default style',
        )
        p.subtitles.setStyle({ authored: true, embeddedFonts: true })
        const ready = (s) => s.activeCues.some((c) => c.text === '\uea60' && c.appearance?.embedded)
        await until(ready, 'Missing attached typeface')
        p.play()
        await until((s) => s.currentTime > 0.4, 'ASS playback stalled')
        p.pause()
        const text = [...stage.querySelectorAll('[data-xvp-captions] span')].find(
          (el) => el.textContent === '\uea60',
        )
        check(
          ready(p.playback) &&
            text &&
            aliases().length === 1 &&
            getComputedStyle(text).fontFamily.includes(aliases()[0].family) &&
            getComputedStyle(text).color === 'rgb(255, 255, 0)',
          'ASS paint',
        )
        p.subtitles.setStyle({})
        check(
          !aliases().length && !p.playback.activeCues.some((c) => c.appearance),
          'Stale embedded style',
        )
        p.subtitles.select(null)
        p.subtitles.setStyle({ authored: true })
        p.subtitles.load(
          '[V4 Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, Bold, Alignment\nStyle: Main,Missing,24,255,-1,6\n[Events]\nDialogue: Marked=0,0:00:00.00,0:00:04.50,Main,,0,0,0,,Classic',
        )
        await until((s) => s.activeCues[0]?.text === 'Classic', 'Missing SSA')
        const cue = p.playback.activeCues[0]
        check(
          cue.appearance?.color === '#ff0000ff' &&
            cue.appearance.bold &&
            !cue.appearance.embedded &&
            cue.anchorY === 0 &&
            cue.anchorX === 0.5,
          'SSA fallback',
        )
        return 'ASS attachment / color / opt-out and SSA fallback'
      } finally {
        p.subtitles.setStyle({})
        p.subtitles.load(null)
        p.subtitles.select(null)
      }
    },
    'TTML timing and styles': async () => {
      await p.open(title)
      const xml = `<tt xmlns="http://www.w3.org/ns/ttml" xmlns:s="http://www.w3.org/ns/ttml#styling"
        xmlns:p="http://www.w3.org/ns/ttml#parameter" p:frameRate="30" p:frameRateMultiplier="1000 1001" p:tickRate="90000">
        <head><styling>
          <style xml:id="a" style="b" s:fontWeight="bold"/>
          <style xml:id="b" s:textDecoration="underline"/>
        </styling><layout>
          <region xml:id="top" s:origin="10% 12%" s:extent="70% 20%" s:textAlign="right"/>
        </layout></head>
        <body region="top"><p begin="45045t" dur="30f" style="a">Wave</p></body>
      </tt>`
      const cue = () => stage.querySelector('[data-xvp-captions] b u')?.textContent
      try {
        p.subtitles.load(xml)
        p.play()
        await until((s) => s.currentTime > 0.6 && cue() === 'Wave', 'TTML paint')
        p.pause()
        let rejected = false
        try {
          p.subtitles.load(xml.replace('style="b"', 'style="a"'))
        } catch {
          rejected = true
        }
        check(rejected && cue() === 'Wave', 'TTML replacement')
        p.seek(2)
        await seeked(2)
        await until((s) => !s.activeCues.length && !cue(), 'TTML clear')
        p.seek(1)
        await seeked(1)
        await until((s) => s.activeCues[0]?.text === 'Wave' && cue() === 'Wave', 'TTML return')
        await until(() => {
          const box = stage.querySelector('[data-xvp-captions] b u')?.closest('span')
          if (!box || box.style.textAlign !== 'right') return false
          const plane = box.parentElement.parentElement.getBoundingClientRect()
          const rect = box.getBoundingClientRect()
          return (
            plane.width > 0 &&
            plane.height > 0 &&
            Math.abs(rect.left - plane.left - plane.width * 0.1) <= 1 &&
            Math.abs(rect.top - plane.top - plane.height * 0.12) <= 1 &&
            Math.abs(rect.width - plane.width * 0.7) <= 1
          )
        }, 'TTML region')
        return 'Frame and tick timing + region + chained styles + cycle rejection'
      } finally {
        p.subtitles.load(null)
      }
    },
    'MP3 radio': async () => {
      check(metered, 'Missing silent monitor')
      await p.open('/radio-mp3', { protocol: 'icy' })
      check(p.playback.audioOnly && p.playback.live, 'Wrong radio state')
      try {
        p.volume = 1
        p.play()
        await until((s) => s.currentTime > 1.1, 'Radio stalled')
        await window.signal('radio', [0, 0.475], [0, 0.475])
        await until(() => p.metadataBetween(0, 6).length >= 3, 'Missing ICY updates')
        const updates = p.metadataBetween(0, 6)
        check(
          updates.length === 3 &&
            ['صوت', 'Signal <b>two</b>', ''].every(
              (t, i) =>
                updates[i].title === t &&
                Math.abs(updates[i].start - [0.512, 1.024, 2.048][i]) < 0.05,
            ),
          'Wrong ICY titles or timestamps',
        )
        return '750 Hz in both channels and three ICY updates'
      } finally {
        p.volume = 0
        p.pause()
      }
    },
    'WebGL views': async () => {
      await openGrid('/quadrants.mov')
      check(!p.metadataBetween(0, 6).length, 'Stale metadata')
      const canvas = stage.querySelector('canvas')
      const view = async (options) => {
        p.picture.setShader({ width: 160, height: 80, ...options })
        await Promise.resolve()
        check(
          canvas.width === 160 && canvas.height === 80 && !p.playback.filterFailed,
          'Shader failed',
        )
      }
      await view({ stereo: { layout: 'side-by-side', eye: 'right' } })
      pixel(canvas, 40, 20, [0, 0, 255])
      await view({ panorama: { yaw: -90, pitch: -45, fieldOfView: 80 } })
      pixel(canvas, 80, 40, [0, 255, 0])
      await view({ source: 'vec3 shade(vec3 rgb,vec2 uv,float time){return rgb.bgr;}' })
      pixel(canvas, 40, 20, [0, 0, 255])
      p.picture.setShader(null)
      check(canvas.width === 480 && canvas.height === 240, 'Original dimensions lost')
      pixel(canvas, 120, 60, [255, 0, 0])
      return 'Right eye / off-axis panorama / color swap / original'
    },
    'H.264 color': async () => {
      await openGrid('/quadrants.mp4')
      return 'Four SDR patches within 12 levels via ' + p.playback.decoder
    },
    'HDR to SDR': async () => {
      for (const [transfer, gray, warm, cool] of [
        ['smpte2084', [138, 140], [255, 147, 111], [0, 197, 255]],
        ['arib-std-b67', [133, 134], [195, 145, 128], [115, 162, 188]],
      ]) {
        const bytes = await (await fetch('/bench/' + transfer + '.mp4')).blob()
        await p.open(bytes, { protocol: 'file', toneMapping: 'sdr' })
        check(p.playback.decoder === 'FFmpeg · WASM', 'Wrong HDR decoder')
        const canvas = stage.querySelector('canvas')
        gray.forEach((v, i) => pixel(canvas, 16 + 32 * i, 8, [v, v, v, 255], 0))
        pixel(canvas, 208, 48, warm, 2)
        p.play()
        await until((s) => s.currentTime > 1.2, 'HDR playback stalled')
        p.pause()
        pixel(canvas, 208, 48, cool, 2)
        p.seek(0.375)
        await seeked(0.375)
        pixel(canvas, 208, 48, warm, 2)
      }
      return 'PQ and HLG fine steps / color change / seek'
    },
    'Browser HDR10': () => browserHdr(true),
    'Browser HLG': () => browserHdr(false),
    'HDR10+ base pictures': async () => {
      const pair = [],
        errors = []
      for (const index of [0, 1]) {
        try {
          pair.push(await hdrTrial('curve-' + index, true, index === 1))
        } catch (error) {
          const clipLabel = index ? 'Dynamic' : 'Static'
          errors.push(clipLabel + ' ' + (error instanceof Failure ? error.message : 'load'))
        }
      }
      if (errors.length) throw new Failure(errors.join(' / ').slice(0, 120))
      return (
        'Maximum SDR difference XVP ' +
        dynamicDifference(pair, 'xvp') +
        ' plain ' +
        dynamicDifference(pair, 'bare')
      )
    },
    'Field selection': async () => {
      const file = new File([await (await fetch('/fields.mov')).blob()], 'fields.mov')
      await p.open(file, { protocol: 'file', software: true })
      const canvas = stage.querySelector('canvas')
      const rows = () => canvas.getContext('2d').getImageData(32, 0, 1, 64).data
      const original = rows()
      check(original[0] === 48 && original[6] === 51, 'Missing source fields')
      for (const field of ['top', 'bottom']) {
        p.picture.setShader({ width: 128, height: 64, deinterlace: field })
        await Promise.resolve()
        check(!p.playback.filterFailed, 'Field shader failed')
        const samples = rows()
        for (let y = 0; y < 64; y++) {
          const first = field === 'top'
          const row = first ? Math.min(y, 62) : Math.max(y, 1)
          check(
            Math.abs(samples[4 * y + (first ? 0 : 2)] - 48 - 3 * row) <= 1 &&
              samples[4 * y + (first ? 2 : 0)] === 0,
            'Mixed fields',
          )
        }
      }
      return 'All 64 rows from each selected field'
    },
    'Film cadence': async () => {
      for (const order of ['top', 'bottom']) {
        const file = new File([await (await fetch('/film-' + order + '.mov')).blob()], 'film.mov')
        await p.open(file, { protocol: 'file', software: true })
        p.picture.setInverseTelecine(order + '-first')
        p.seek(1.43)
        await seeked(1.43)
        const ctx = stage.querySelector('canvas').getContext('2d')
        const samples = ctx.getImageData(32, 0, 1, 64).data
        for (let y = 0; y < 64; y++)
          check(Math.abs(samples[4 * y] - 156) <= 1, 'Wrong reconstructed film field')
        check(p.stepFrame(-1), 'Backward step failed')
        await seeked(33 / 24)
        check(
          Math.abs(ctx.getImageData(32, 5, 1, 1).data[0] - 152) <= 1,
          'Wrong previous film frame',
        )
      }
      return '2 to 3 recovery and backward step in both orders'
    },
    'Extra views': async () => {
      await openGrid('/quadrants.mov')
      const views = []
      const canvases = []
      try {
        for (const fit of ['contain', 'cover']) {
          const canvas = document.createElement('canvas')
          canvas.width = canvas.height = 100
          canvases.push(canvas)
          stage.after(canvas)
          views.push(p.picture.attach(canvas, fit))
        }
        pixel(canvases[0], 10, 10, [0, 0, 0])
        pixel(canvases[0], 2, 27, [255, 0, 0])
        pixel(canvases[1], 10, 10, [255, 0, 0])
        p.seek(1.25)
        await seeked(1.25)
        pixel(canvases[0], 2, 27, [0, 0, 0])
        views[0].close()
        check(!views[0].active && views[1].active, 'Unexpected view retirement')
        pixel(canvases[1], 80, 10, [0, 0, 255])
        return 'Separate contain and cover views after seek'
      } finally {
        for (const view of views) view.close()
        for (const canvas of canvases) canvas.remove()
      }
    },
    'Public MP4': async () => {
      await p.open(title, { output: 'browser' })
      const state = p.playback.castState
      check(
        ['unsupported', 'disconnected'].includes(state) && p.playback.castAvailable === undefined,
        'Unexpected receiver state',
      )
      await motion()
      p.pause()
      p.seek(3.25)
      await seeked(3.25)
      return 'Local browser playback / receiver ' + state
    },
    Progress: async () => {
      const n = p.navigation
      try {
        await p.open(title)
        n.setMarkers([
          { kind: 'intro', start: 0, end: 1.25 },
          { kind: 'credits', start: 3, end: 4 },
        ])
        check(n.skipMarker(), 'Missing intro')
        await seeked(1.25)
        const picture = frame()
        n.bookmark('First')
        p.seek(3.25)
        await seeked(3.25)
        check(frame() !== picture, 'Missing second picture')
        await n.save(profile, 'title')
        check(n.skipMarker(), 'Missing credits')
        await seeked(4)
        await p.open(title)
        check(await n.restore(profile, 'title'), 'No saved record')
        await seeked(3.25)
        n.goToBookmark(0)
        await seeked(1.25)
        check(frame() === picture, 'Bookmark picture mismatch')
        return 'Restored and checked bookmarked picture'
      } finally {
        await clearViewingHistory(profile)
      }
    },
    'Browser MP4': async () => {
      const file = await (await fetch(title)).blob()
      await p.open(file, { protocol: 'file', output: 'browser' })
      check(p.playback.decoder === 'Browser file', 'Missing browser route')
      await motion()
      p.pause()
      const time = p.playback.currentTime
      await p.output.useManaged()
      await seeked(time)
      return 'Switched to ' + p.playback.decoder
    },
    Offline: async () => {
      const downloads = await openDownloads({ name: profile })
      try {
        const download = downloads.add(title)
        await download.finished()
        await p.open(download)
        await motion()
        p.pause()
        await download.remove()
        return 'Played from the disk'
      } finally {
        downloads.close()
      }
    },
    'Live replay': async () => {
      await p.open('/event.m3u8?run=' + token, { protocol: 'hls', adaptive: { historySeconds: 5 } })
      await motion()
      p.pause()
      const t = p.playback.currentTime
      check(p.instantReplay(0.3), 'No local replay')
      await seeked(t - 0.3)
      check(p.goLive(), 'No live edge')
      return 'Rewound and returned to live'
    },
    'HLS part recovery': async () => {
      await p.open('/parts-case/index.m3u8?stream=main', { protocol: 'hls' })
      const video = stage.querySelector('video')
      check(p.playback.live && video, 'Missing live parts')
      p.play()
      await until(() => video.currentTime > 0.1, 'Part playback stalled')
      await post({ parts: 'release' })
      await until(
        (s) =>
          !s.live && video.buffered.length && video.buffered.end(video.buffered.length - 1) > 5.99,
        'Incomplete parent',
      )
      check(
        video.buffered.length === 1 &&
          video.buffered.start(0) === 0 &&
          Math.abs(video.buffered.end(0) - (6 + 1024 / 48000)) < 0.001,
        'Parent buffer gap',
      )
      await until(() => video.currentTime > 1.1, 'Missing parent playback')
      const bitmap = document.createElement('canvas').getContext('2d')
      bitmap.drawImage(video, 0, 0)
      check(
        video.currentTime < 1.5 && bitmap.getImageData(32, 32, 1, 1).data[0] > 220,
        'Missing parent marker',
      )
      await until(() => video.currentTime > 2.2, 'Next segment stalled')
      p.pause()
      await post({ parts: 'verify' })
      return 'Stale reload + missing picture + continuous buffer'
    },
    'DASH list refresh': async () => {
      await p.open('/media/rolling-list.mpd', { protocol: 'dash' })
      check(p.playback.live && p.playback.state === 'paused', 'Expected live list')
      await motion()
      const first = frame()
      await post({ list: 'advance' })
      await until((s) => s.currentTime > 2.4, 'List refresh stalled')
      p.pause()
      check(frame() !== first && p.playback.retries === 0, 'Missing new list picture')
      await post({ list: 'verify' })
      return 'Inherited ranges + expired fragment skipped + one initialization'
    },
    'Chunked DASH': async () => {
      // Safari plays the sound of a segment once all of it is here, as the guide says. So
      // it opens the stream after the rest has come, which the server refuses to send
      // before both tracks were asked for.
      const whole = navigator.vendor.startsWith('Apple')
      const opening = p.open('/media/chunks.mpd', { protocol: 'dash' })
      if (whole) {
        const sent = () =>
          post({ release: true }).then(
            () => true,
            () => false,
          )
        for (let tries = 0; !(await sent()); tries++) {
          check(tries < 100, 'Nothing was asked for')
          await new Promise((resolve) => setTimeout(resolve, 50))
        }
      }
      await opening
      await motion()
      if (!whole) await post({ release: true })
      await until((s) => s.currentTime > 2.35, 'Tail stalled')
      p.pause()
      return whole ? 'Motion after release' : 'Motion before and after release'
    },
    Shutdown: async () => {
      await p.open(title, { protocol: 'file', software: true })
      await motion()
      const result = await p.shutdown()
      check(result.acknowledgedWorkers > 0, 'No active workers')
      check(!result.forcedWorkers, 'Forced worker termination')
      return result.acknowledgedWorkers + ' worker acknowledgments'
    },
  }
  const unique = [...new Set(checks)]
  if (
    unique.length !== Object.keys(trials).length ||
    unique.some((name) => !Object.hasOwn(trials, name))
  )
    throw Error('Installed SDK check list does not match the available tests')
  const elements = document.querySelectorAll('li')
  let opened = false
  try {
    await p.open(title)
    opened = true
  } catch {
    label.textContent = 'File open failed'
  }
  const metered = finishMeterSetup()
  button.disabled = false
  label.textContent = 'Ready for muted playback'
  button.onclick = async () => {
    button.disabled = true
    let failures = 0
    for (const [i, name] of checks.entries()) {
      const trial = trials[name]
      label.textContent = 'Checking ' + name
      const start = performance.now()
      let status = 'pass',
        detail
      try {
        if (i === 0) check(opened, 'File open failed')
        detail = await trial()
      } catch (e) {
        status = 'fail'
        failures++
        detail = e instanceof Failure ? e.message : 'SDK operation failed'
      }
      const elapsed = Math.round(performance.now() - start)
      elements[i].textContent = name + ' · ' + status + ' · ' + detail
      try {
        await post({ name, status, detail, elapsed })
      } catch {
        label.textContent = 'Report rejected'
        p.destroy()
        return
      }
    }
    p.destroy()
    label.textContent = 'Checks complete · ' + failures + ' failed'
  }
}
