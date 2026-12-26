import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { once } from 'node:events'
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as pause } from 'node:timers/promises'
import { fixtures, dir as formats, makeFixtures } from '../../../apps/site/formats.bench.mjs'
import { ivf } from './av2-media.mjs'
import { encode } from './encode.mjs'
import { steadySound } from './steady-sound.mjs'
import { bitmapFixture } from './test-bitmap.mjs'
import { checkRenewal, decoderThief, renewalFiles } from './test-renewal.mjs'
import { checkTransport, transportStreams } from './test-transport.mjs'

/** The files of the package that hold FFmpeg, as a bundler names them. */
const FFMPEG = /^(reader|ffmpeg|extra|av2)-[^/]*\.(mjs|wasm)$/

// What Chrome plays of each file in the format benchmark while FFmpeg is off.
// The documents give these numbers, so a change here is a change there.
const table = {
  'mp4-h264-aac.mp4': 'all',
  'mp4-h264-ac3.mp4': 'all',
  'mp4-hevc-aac.mp4': 'all',
  'mp4-av1-opus.mp4': 'all',
  'mp4-mpeg4-mp3.mp4': 'all',
  'mov-prores-pcm.mov': 'nothing',
  'mov-h264-alac.mov': 'picture',
  'mkv-h264-aac.mkv': 'all',
  'mkv-hevc-eac3.mkv': 'all',
  'mkv-h264-dts.mkv': 'picture',
  'mkv-vp9-opus.mkv': 'all',
  'mkv-av1-flac.mkv': 'all',
  'mkv-h264-truehd.mkv': 'picture',
  'webm-vp8-vorbis.webm': 'all',
  'webm-vp9-opus.webm': 'all',
  'avi-mpeg4-mp3.avi': 'all',
  'avi-mjpeg-pcm.avi': 'nothing',
  'wmv-wmv2-wma.wmv': 'nothing',
  'flv-h264-aac.flv': 'nothing',
  'ts-h264-aac.ts': 'nothing',
  'ts-mpeg2-ac3.ts': 'nothing',
  'mpg-mpeg2-mp2.mpg': 'nothing',
  'mpg-mpeg1-mp2.mpg': 'nothing',
  'mxf-mpeg2-pcm.mxf': 'nothing',
}

/** The finished application on a site that never got the FFmpeg files. */
async function siteWithout(dist, media) {
  const left = []
  const asked = []
  const files = new Map([['/', readFileSync(join(dist, 'index.html'))]])
  for (const name of readdirSync(join(dist, 'assets')))
    if (FFMPEG.test(name)) left.push(name)
    else files.set('/assets/' + name, readFileSync(join(dist, 'assets', name)))
  for (const [name, bytes] of media) files.set('/media/' + name, bytes)
  const types = { html: 'text/html', js: 'text/javascript', wasm: 'application/wasm' }
  const server = createServer((req, res) => {
    const path = new URL(req.url, 'http://localhost').pathname.replace('/nested/', '/')
    const file = files.get(path)
    if (FFMPEG.test(path.split('/').pop())) asked.push(path)
    // The page of the full site opens media from here as well.
    res.setHeader('Access-Control-Allow-Origin', '*')
    res.setHeader('Access-Control-Allow-Headers', 'Range')
    if (req.method === 'OPTIONS') return res.writeHead(204).end()
    if (!file) return res.writeHead(404).end()
    const type = path === '/' ? 'html' : path.split('.').pop()
    res.setHeader('Content-Type', types[type] ?? 'application/octet-stream')
    const [, from, to] = req.headers.range?.match(/^bytes=(\d+)-(\d*)$/) ?? []
    if (!from) return res.writeHead(200, { 'Content-Length': file.length }).end(file)
    const end = Math.min(Number(to || Infinity), file.length - 1)
    res.setHeader('Content-Range', `bytes ${from}-${end}/${file.length}`)
    res.writeHead(206).end(file.subarray(Number(from), end + 1))
  })
  server.listen(0, '127.0.0.1')
  await once(server, 'listening')
  return {
    left,
    asked,
    url: `http://127.0.0.1:${server.address().port}/nested/`,
    close() {
      server.close()
      server.closeAllConnections()
    },
  }
}

// Runs in the page before the application. The checks look at what comes out:
// the colors on the canvas or the video element, and the tone for the speakers.
function instruments() {
  let analyser
  const connect = AudioNode.prototype.connect
  AudioNode.prototype.connect = function (target, ...ports) {
    if (target instanceof AudioDestinationNode && analyser?.context !== this.context) {
      analyser = this.context.createAnalyser()
      analyser.fftSize = 2048
      analyser.smoothingTimeConstant = 0
      connect.call(this, analyser)
    }
    return connect.call(this, target, ...ports)
  }
  const sleep = (time) => new Promise((resolve) => setTimeout(resolve, time))
  window.fetchFile = async (name) => {
    const response = await fetch('media/' + name)
    if (!response.ok) throw Error('No ' + name)
    return new File([await response.blob()], name)
  }
  /** The loudest tone now, or undefined while there is silence. */
  window.pitch = () => {
    if (!analyser) return
    const spectrum = new Float32Array(1024)
    analyser.getFloatFrequencyData(spectrum)
    const peak = spectrum.indexOf(Math.max(...spectrum))
    if (spectrum[peak] > -60) return (peak * analyser.context.sampleRate) / analyser.fftSize
  }
  const canvas = new OffscreenCanvas(64, 36)
  const context = canvas.getContext('2d', { willReadFrequently: true })
  window.color = (source) => {
    context.drawImage(source, 0, 0, 64, 36)
    const [r, g, b] = context.getImageData(16, 9, 1, 1).data
    const high = [r, g, b].filter((value) => value > 140).length
    const low = [r, g, b].filter((value) => value < 110).length
    if (high !== 1 || low !== 2) return ''
    return r > 140 ? 'red' : g > 140 ? 'green' : 'blue'
  }
  /** Play a file of the benchmark and tell which parts of it came out. */
  window.playWhole = async (name) => {
    const p = window.player
    const file = await window.fetchFile(name)
    const start = performance.now()
    try {
      await p.open(file, { protocol: 'file' })
    } catch (error) {
      const { code, message } = error
      return { result: 'nothing', code, message, time: performance.now() - start }
    }
    const shown = []
    let heard = 0
    await p.play()
    for (const limit = performance.now() + 15000; performance.now() < limit; await sleep(20)) {
      const { state, presented, message } = p.playback
      if (state === 'error') return { result: 'nothing', message }
      const picture = presented && document.querySelector('#stage canvas')
      const color = picture && window.color(picture)
      if (color && color !== shown.at(-1)) shown.push(color)
      if (Math.abs((window.pitch() ?? 0) - 1000) < 60) heard++
      if (state === 'ended') break
    }
    const picture = shown.join() === 'red,green,blue'
    const tracks = p.tracks.list.map(({ kind, codec }) => kind + ' ' + codec)
    return {
      result: picture ? (heard > 5 ? 'all' : 'picture') : 'part',
      shown,
      heard,
      tracks,
      message: p.playback.message,
    }
  }
  /** How something ended that must not work, and after how long. */
  window.refusal = async (run) => {
    const start = performance.now()
    const failure = await run().then(
      () => undefined,
      (error) => error,
    )
    const { name, code, message } = failure ?? {}
    return { name, code, message, time: Math.round(performance.now() - start) }
  }
}

function needs(what, { code, message, time }, name) {
  assert.equal(message, `This ${what} needs FFmpeg, which is turned off.`, name)
  assert.equal(code, 'unsupported', name)
  assert.ok(time < 3000, `${name} took ${time} ms to fail`)
}

/** Play the finished package while FFmpeg is off, and on again. */
export function withoutFFmpegSuite(media, root, corpus) {
  async function checkFormats(page) {
    assert.deepEqual(
      Object.keys(table),
      fixtures.map(([name]) => name),
    )
    // A browser may lack a codec. Chrome has them all on a current computer.
    const lacking = await page.evaluate(async () => {
      const codecs = { hevc: 'hvc1.1.6.L93.B0', av1: 'av01.0.00M.08' }
      const lacks = async ([, codec]) =>
        !(await VideoDecoder.isConfigSupported({ codec })).supported
      const answers = await Promise.all(Object.entries(codecs).map(lacks))
      return Object.keys(codecs).filter((_, i) => answers[i])
    })
    const got = {}
    for (const [name, , , audio] of fixtures) {
      const seen = await page.evaluate((file) => window.playWhole(file), name)
      got[name] = seen.result
      if (seen.result === 'nothing') needs('file', seen, name)
      if (seen.result !== 'picture') continue
      // The menu still lists the sound, and the player says that it is missing.
      const codec = audio.toLowerCase()
      const missing = audio.toUpperCase() + ' audio needs FFmpeg, which is turned off.'
      assert.deepEqual(seen.tracks, ['audio ' + codec], name)
      assert.equal(seen.message, 'Playing without sound. ' + missing, name)
    }
    const expected = { ...table }
    for (const name of Object.keys(table))
      if (lacking.some((codec) => name.includes(codec))) expected[name] = 'nothing'
    assert.deepEqual(got, expected)
    const count = (result) => Object.values(got).filter((value) => value === result).length
    console.log(
      `Passed ${fixtures.length} formats without FFmpeg:`,
      `${count('all')} whole, ${count('picture')} without sound, ${count('nothing')} not at all`,
    )
  }

  async function checkRefusals(page) {
    const open = {
      software: ['mp4-h264-aac.mp4', { software: true }],
      'tone mapping': ['mp4-h264-aac.mp4', { toneMapping: 'sdr' }],
      music: ['song.mid'],
      AV2: ['clip.ivf'],
      MP3: ['audio-mp3.mp3'],
      WAV: ['audio-pcm.wav'],
      garbage: ['garbage.mp4'],
    }
    for (const [name, [file, options]] of Object.entries(open)) {
      const failure = await page.evaluate(
        async ([source, settings]) => {
          const blob = await window.fetchFile(source)
          return window.refusal(() => window.player.open(blob, { protocol: 'file', ...settings }))
        },
        [file, options],
      )
      needs('file', failure, name)
    }
    // The name of a remote file tells early that a warm module would help.
    for (const name of ['flv-h264-aac.flv', 'audio-mp3.mp3']) {
      const failure = await page.evaluate(
        (path) => window.refusal(() => window.player.open(new URL(path, location.href).href)),
        'media/' + name,
      )
      needs('file', failure, 'remote ' + name)
    }
    const jobs = await page.evaluate(async () => {
      const p = window.player
      const movie = await window.fetchFile('mp4-h264-aac.mp4')
      const music = await window.fetchFile('audio-mp3.mp3')
      const sound = await window.fetchFile('audio-only.mp4')
      const flash = await window.fetchFile('flv-h264-aac.flv')
      await p.open(movie)
      const failures = {}
      const refuse = async (name, run) => (failures[name] = await window.refusal(run))
      await refuse('probe', () => p.probe(flash))
      await refuse('decodeFile', async () => {
        const options = { onVideo: (frame) => frame.close(), onAudio() {}, end: 1 }
        await window.decodeFile(movie, options)
      })
      await refuse('sequence', async () => {
        const clips = [0, 1].map((start) => ({ source: sound, start, end: start + 1 }))
        await window.prepareAudioSequence(clips)
      })
      await refuse('external sound', () => p.sound.setExternal(music))
      p.seek(2)
      while (p.playback.state !== 'paused' || Math.abs(p.playback.currentTime - 2) > 0.05)
        await new Promise(requestAnimationFrame)
      await refuse('reverse', () => p.playReverse())
      return failures
    })
    for (const [name, failure] of Object.entries(jobs)) needs('file', failure, name)
    // None of that harmed the open movie.
    await page.evaluate(() => window.player.play())
    await page.waitForFunction(() => window.player.playback.currentTime > 2.4)
    console.log('Passed refusals without FFmpeg')
  }

  async function checkTracks(page) {
    const captions = await page.evaluate(async () => {
      const p = window.player
      const showing = async (condition) => {
        for (const limit = performance.now() + 5000; !condition();) {
          if (performance.now() > limit) throw Error('Nothing to see')
          await new Promise(requestAnimationFrame)
        }
      }
      const text = {}
      for (const name of ['captions-subrip.mkv', 'captions-mov_text.mp4', 'captions-ass.mkv']) {
        await p.open(await window.fetchFile(name))
        p.subtitles.select(p.subtitles.list[0].index)
        await p.play()
        await showing(() => p.playback.activeCues.length)
        text[name] = p.playback.subtitleError
      }
      await p.open(await window.fetchFile('bitmaps.mkv'))
      const bitmap = { listed: p.subtitles.list.length }
      p.subtitles.select(p.subtitles.list[0].index)
      await showing(() => p.playback.subtitleError)
      bitmap.error = p.playback.subtitleError
      await p.play()
      await showing(() => p.playback.currentTime > 0.5)
      bitmap.state = p.playback.state
      return { text, bitmap }
    })
    for (const [name, error] of Object.entries(captions.text))
      assert.ok(!error, name + ': ' + error)
    assert.deepEqual(captions.bitmap, {
      listed: 3,
      error: 'This subtitle track needs FFmpeg, which is turned off.',
      state: 'playing',
    })
    const sound = await page.evaluate(async () => {
      const p = window.player
      await p.open(await window.fetchFile('two-sounds.mkv'))
      await p.play()
      const [first, second] = p.tracks.list.filter(({ kind }) => kind === 'audio')
      const failure = await window.refusal(() => p.tracks.select('audio', second.index))
      const { currentTime } = p.playback
      while (p.playback.currentTime < currentTime + 0.4) await new Promise(requestAnimationFrame)
      const heard = p.tracks.list.find((track) => track.kind === 'audio' && track.selected)
      return { failure, kept: heard.index === first.index, pitch: window.pitch() }
    })
    needs('audio track', sound.failure, 'DTS track')
    assert.ok(sound.kept)
    assert.ok(Math.abs(sound.pitch - 440) < 30, 'The first sound stopped: ' + sound.pitch)
    console.log('Passed tracks without FFmpeg')
  }

  async function checkSources(page) {
    const plays = (source, protocol) =>
      page.evaluate(
        async ([address, kind]) => {
          const p = window.player
          await p.open(address, { protocol: kind })
          await p.play()
          const start = p.playback.currentTime
          const limit = performance.now() + 10000
          while (p.playback.currentTime < start + 1) {
            if (p.playback.state === 'error') throw Error(p.playback.message)
            if (performance.now() > limit) throw Error('Stalled in ' + p.playback.state)
            await new Promise(requestAnimationFrame)
          }
          return { live: p.playback.live, retries: p.playback.retries, pitch: window.pitch() }
        },
        [source, protocol],
      )
    const preview = () =>
      page.evaluate(async () => {
        const image = await createImageBitmap(await window.player.thumbnail(1.5, 160))
        return image.width
      })
    await page.evaluate(async () => {
      const p = window.player
      await p.open(await window.fetchFile('audio-only.mp4'))
      await p.play()
      while (p.playback.currentTime < 0.5) await new Promise(requestAnimationFrame)
      if (!window.pitch()) throw Error('No sound from a file without picture')
    })
    const filmed = await page.evaluate(() => window.playWhole('pcm.mov'))
    assert.equal(filmed.result, 'picture', JSON.stringify(filmed))
    assert.equal(
      filmed.message,
      'Playing without sound. PCM audio needs FFmpeg, which is turned off.',
    )
    const recorded = await page.evaluate(() => window.playWhole('recording.mp4'))
    assert.equal(recorded.result, 'all', JSON.stringify(recorded))
    for (const name of ['mp4-h264-aac.mp4', 'mkv-vp9-opus.mkv', 'fragmented.mp4']) {
      await plays(new URL('media/' + name, site.url).href)
      assert.equal(await preview(), 160, name)
    }
    for (const [path, protocol] of [
      ['/low.m3u8', 'hls'],
      ['/ladder.m3u8', 'hls'],
      ['/vod.mpd', 'dash'],
      ['/ladder.mpd', 'dash'],
    ]) {
      const { retries } = await plays(media.url + path, protocol)
      assert.equal(retries, 0, path)
      assert.equal(await preview(), 160, path)
    }
    const { live } = await plays(media.url + '/live.m3u8', 'hls')
    assert.equal(live, true)
    const radio = await plays(media.url + '/radio-mp3', 'icy')
    assert.ok(Math.abs(radio.pitch - 750) < 30, 'The station sounds at ' + radio.pitch)
    console.log('Passed files, previews, HLS, DASH, live and radio without FFmpeg')
  }

  const checkStreamKinds = (page) => checkTransport(page, media.url)

  async function checkStreamRefusals(page) {
    for (const [path, protocol] of [
      ['/broadcast/main.m3u8', 'hls'],
      ['/channel.ts', 'ts-wasm'],
    ]) {
      const failure = await page.evaluate(
        ([url, kind]) => window.refusal(() => window.player.open(url, { protocol: kind })),
        [media.url + path, protocol],
      )
      needs('stream', failure, path)
      console.log('  ', path, 'failed after', failure.time, 'ms')
    }
    assert.equal(await page.evaluate(() => window.player.playback.retries), 0)
    console.log('Passed streams that need FFmpeg without it')
  }

  // One page of the full site: the setting counts from the moment it changes.
  async function checkSwitch(page) {
    const asked = []
    const note = (request) => {
      const name = new URL(request.url()).pathname.split('/').pop()
      if (FFMPEG.test(name)) asked.push(name)
    }
    page.on('request', note)
    const open = (name) =>
      page.evaluate((url) => window.player.open(url), new URL('media/' + name, site.url).href)
    page.setDefaultTimeout(10000)
    await page.evaluate(() => window.setFFmpeg(false))
    await assert.rejects(open('flv-h264-aac.flv'), /needs FFmpeg, which is turned off/)
    assert.deepEqual(asked, [])
    await page.evaluate(() => window.setFFmpeg(true))
    await open('flv-h264-aac.flv')
    assert.ok(asked.some((name) => name.startsWith('reader-')))
    await page.evaluate(async (url) => {
      await window.player.open(url, { protocol: 'file', software: true })
      window.setFFmpeg(false)
    }, media.url + '/movie.mp4')
    asked.length = 0
    await page.evaluate(() => window.player.seek(3))
    await page.waitForFunction(() => window.player.playback.state === 'error')
    const message = await page.evaluate(() => window.player.playback.message)
    assert.match(message, /needs FFmpeg, which is turned off/)
    await pause(300)
    assert.deepEqual(asked, [])
    await page.evaluate(() => window.setFFmpeg(true))
    page.off('request', note)
    console.log('Passed turning FFmpeg off and on in a running page')
  }

  let site
  return async function checkWithoutFFmpeg(full) {
    makeFixtures()
    if (!media.routes.has('/broadcast/main.m3u8')) transportStreams(media.routes)
    const files = new Map(fixtures.map(([name]) => [name, readFileSync(join(formats, name))]))
    for (const name of [
      'audio-mp3.mp3',
      'audio-pcm.wav',
      'audio-only.mp4',
      'fragmented.mp4',
      'garbage.mp4',
      'captions-subrip.mkv',
      'captions-mov_text.mp4',
      'captions-ass.mkv',
    ])
      files.set(name, readFileSync(join(corpus, name)))
    files.set('song.mid', midi())
    files.set('clip.ivf', ivf())
    files.set('bitmaps.mkv', bitmapFixture())
    files.set('two-sounds.mkv', twoSounds())
    files.set('recording.mp4', recording())
    files.set('pcm.mov', camera())
    for (const [name, bytes] of renewalFiles()) files.set(name, bytes)
    const dist = join(root, 'dist')
    assert.ok(existsSync(dist), 'Build the application first')
    site = await siteWithout(dist, files)
    const page = await full.context().browser().newPage()
    try {
      // Four pairs. A new module of FFmpeg has to come with a new name here.
      assert.equal(site.left.length, 8, site.left.join())
      const wanted = []
      page.on('request', (request) => {
        const name = new URL(request.url()).pathname.split('/').pop()
        if (FFMPEG.test(name)) wanted.push(name)
      })
      const errors = []
      page.on('pageerror', (error) => errors.push(error.message))
      page.setDefaultTimeout(10000)
      await page.addInitScript(steadySound)
      await page.addInitScript(instruments)
      await page.addInitScript(decoderThief)
      await page.goto(site.url + '?light')
      await page.waitForFunction(() => window.player || window.failure)
      assert.equal(await page.evaluate(() => window.failure), undefined)
      // Beside the player, so that the page may make a sound.
      await page.mouse.click(700, 500)
      for (const run of [
        checkFormats,
        checkRefusals,
        checkTracks,
        checkSources,
        checkStreamKinds,
        checkStreamRefusals,
        checkRenewal,
      ]) {
        await run(page)
        assert.deepEqual([wanted, site.asked], [[], []], run.name + ' asked for FFmpeg')
        assert.deepEqual(errors, [])
      }
      await page.close()
      await checkSwitch(full)
    } finally {
      site.close()
      await page.close()
    }
  }
}

// A Standard MIDI File with one two-second note.
function midi() {
  const track = Buffer.from([0, 0xc0, 0, 0, 0x90, 69, 100, 0x8f, 0, 0x80, 69, 0, 0, 0xff, 0x2f, 0])
  const size = Buffer.alloc(4)
  size.writeUInt32BE(track.length)
  const head = Buffer.from([0, 0, 0, 6, 0, 0, 0, 1, 3, 0xc0])
  return Buffer.concat([Buffer.from('MThd'), head, Buffer.from('MTrk'), size, track])
}

/** A film of the benchmark as a screen recorder writes it, in 90 fragments. */
function recording() {
  const file = join(formats, 'mp4-h264-aac.mp4')
  const flags = 'frag_every_frame+empty_moov+default_base_moof'
  const output = ['-map', '0:v', '-map', '0:a', '-c', 'copy', '-movflags', flags, '-f', 'mp4', '-']
  return execFileSync('ffmpeg', ['-v', 'error', '-nostdin', '-i', file, ...output])
}

/** The same film as cameras store it, with plain samples for its sound. */
function camera() {
  const dir = mkdtempSync(join(tmpdir(), 'xvp-camera-'))
  try {
    const input = ['-i', join(formats, 'mp4-h264-aac.mp4')]
    const output = ['-c:v', 'copy', '-c:a', 'pcm_s16le', join(dir, 'pcm.mov')]
    execFileSync('ffmpeg', ['-v', 'error', '-nostdin', ...input, ...output])
    return readFileSync(join(dir, 'pcm.mov'))
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
}

/** A picture with AAC at 440 Hz and DTS at 880 Hz. */
function twoSounds() {
  const dir = mkdtempSync(join(tmpdir(), 'xvp-sounds-'))
  try {
    const lavfi = (graph) => ['-f', 'lavfi', '-i', graph]
    encode(
      [
        lavfi('testsrc2=size=320x180:rate=25:duration=6'),
        lavfi('sine=frequency=440:sample_rate=48000:duration=6'),
        lavfi('sine=frequency=880:sample_rate=48000:duration=6'),
        ['-map', '0', '-map', '1', '-map', '2', '-ac', '2', '-c:v', 'libx264', '-g', '25'],
        ['-c:a:0', 'aac', '-c:a:1', 'dca', '-strict', '-2', 'sounds.mkv'],
      ].flat(),
      { cwd: dir },
    )
    return readFileSync(join(dir, 'sounds.mkv'))
  } finally {
    rmSync(dir, { recursive: true })
  }
}
