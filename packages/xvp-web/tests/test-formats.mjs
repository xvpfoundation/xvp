import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { ivf, matroska, mp4, wrapMatroska } from './av2-media.mjs'

const ffmpeg = (...args) =>
  execFileSync('ffmpeg', ['-v', 'error', '-nostdin', '-y', ...args], { maxBuffer: 1 << 26 })
const PICTURE = 'testsrc2=size=320x240:rate=25:duration=2'
const TONE = 'sine=frequency=440:duration=2:sample_rate='

// A Standard MIDI File with one two-second note.
function midi() {
  const track = Buffer.from([0, 0xc0, 0, 0, 0x90, 69, 100, 0x8f, 0, 0x80, 69, 0, 0, 0xff, 0x2f, 0])
  const head = Buffer.from([0, 0, 0, 6, 0, 0, 0, 1, 3, 0xc0])
  const size = Buffer.alloc(4)
  size.writeUInt32BE(track.length)
  return Buffer.concat([Buffer.from('MThd'), head, Buffer.from('MTrk'), size, track])
}

// A four-channel module with one looped square wave.
function tracker() {
  const samples = Buffer.alloc(31 * 30)
  samples.writeUInt16BE(16, 22) // length in 16-bit words
  samples[25] = 64 // volume
  samples.writeUInt16BE(16, 28) // loop length
  const pattern = Buffer.alloc(1024)
  pattern.set([0x01, 0xac, 0x10, 0]) // sample 1 at period 428
  const wave = Buffer.alloc(32, 0x60)
  wave.fill(0xa0, 16)
  return Buffer.concat([
    Buffer.alloc(20),
    samples,
    Buffer.from([1, 127]),
    Buffer.alloc(128),
    Buffer.from('M.K.'),
    pattern,
    wave,
  ])
}

// A recording whose transport packets time only one picture in three, as when
// each holds several.
function untimed(data) {
  let count = 0
  for (let at = 0; at < data.length; at += 188) {
    const id = data.readUInt16BE(at + 1)
    if ((id & 0x1fff) !== 0x100 || !(id & 0x4000)) continue
    const head = at + 4 + (data[at + 3] & 0x20 ? 1 + data[at + 4] : 0)
    if (count++ % 3 === 0) continue
    const stamps = data[head + 7] >> 6
    data.fill(0xff, head + 9, head + 9 + (stamps === 3 ? 10 : stamps === 2 ? 5 : 0))
    data[head + 7] &= 0x3f
  }
  return data
}

// One packet that cannot decode takes the pictures up to the next key one.
function damaged(data) {
  let at = 32
  for (let i = 0; i < 3; i++) at += 12 + data.readUInt32LE(at)
  for (let i = 6; i < data.readUInt32LE(at); i++) data[at + 12 + i] = (i * 151 + 77) & 255
  return data
}

// Formats that need the modules loaded on demand, checked against FFmpeg's
// pictures. Common media must never request those modules.
export function formatSuite(media) {
  const dir = mkdtempSync(join(tmpdir(), 'xvp-formats-'))
  const at = (name) => join(dir, name)
  const still = (name) => {
    const args = ['-ss', '1', '-i', at(name), '-frames:v', '1', '-c:v', 'png', '-f', 'image2pipe']
    return 'data:image/png;base64,' + ffmpeg(...args, '-').toString('base64')
  }
  const files = {}
  let recording
  let read = 0
  try {
    ffmpeg(
      '-f',
      'lavfi',
      '-i',
      PICTURE,
      '-f',
      'lavfi',
      '-i',
      TONE + '44100',
      '-c:v',
      'zmbv',
      at('zmbv.avi'),
    )
    ffmpeg(
      '-f',
      'lavfi',
      '-i',
      PICTURE,
      '-f',
      'lavfi',
      '-i',
      TONE + '22050',
      '-c:v',
      'flashsv',
      '-c:a',
      'nellymoser',
      at('flash.flv'),
    )
    // A TTA packet holds about a second, here 200,620 samples.
    ffmpeg('-f', 'lavfi', '-i', TONE + '192000', at('long.tta'))
    ffmpeg('-f', 'lavfi', '-i', PICTURE, '-c:v', 'mjpeg', '-q:v', '3', at('%03d.jpg'))
    const packets = readdirSync(dir)
      .filter((name) => name.endsWith('.jpg'))
      .sort()
      .map((name, time) => ({ time, span: 1, key: true, data: readFileSync(at(name)) }))
    files['zmbv.avi'] = {
      data: readFileSync(at('zmbv.avi')),
      still: still('zmbv.avi'),
      extra: true,
    }
    files['flash.flv'] = {
      data: readFileSync(at('flash.flv')),
      still: still('flash.flv'),
      extra: true,
    }
    files['zlib.mkv'] = {
      data: wrapMatroska('V_MJPEG', { width: 320, height: 240, rate: 25, packets }, true),
      still: still('zmbv.avi'),
    }
    files['long.tta'] = { data: readFileSync(at('long.tta')), tone: 440 }
    files['note.mid'] = { data: midi(), extra: true, tone: 440 }
    files['square.mod'] = { data: tracker(), extra: true, tone: 0 }
    files['clip.ivf'] = { data: ivf(), av2: true }
    files['clip.mp4'] = { data: mp4(), av2: true }
    files['clip.mkv'] = { data: matroska(), av2: true }
    ffmpeg(
      '-f',
      'lavfi',
      '-i',
      'testsrc2=size=320x240:rate=25:duration=60,noise=alls=20:allf=t',
      '-c:v',
      'libx264',
      '-preset',
      'ultrafast',
      '-g',
      '50',
      '-b:v',
      '1500k',
      at('recording.ts'),
    )
    recording = untimed(readFileSync(at('recording.ts')))
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
  for (const [name, { data }] of Object.entries(files))
    media.routes.set('/rare-' + name, (_, res) =>
      res.writeHead(200, { 'Content-Length': data.length }).end(data),
    )
  media.routes.set('/rare-damaged.ivf', (_, res) => res.end(damaged(Buffer.from(ivf()))))
  media.routes.set('/rare-recording.ts', (req, res) => {
    const range = /^bytes=(\d+)-(\d*)$/.exec(req.headers.range ?? '')
    const from = Number(range?.[1] ?? 0)
    const to = Math.min(Number(range?.[2] || Infinity), recording.length - 1)
    read += to + 1 - from
    res.writeHead(range ? 206 : 200, {
      'Accept-Ranges': 'bytes',
      'Content-Length': to + 1 - from,
      ...(range && { 'Content-Range': `bytes ${from}-${to}/${recording.length}` }),
    })
    res.end(recording.subarray(from, to + 1))
  })

  // Pictures keep their time after ones that could not be decoded.
  async function checkDamage(page) {
    const seen = await page.evaluate(async (url) => {
      const p = window.player
      await p.open(url, { protocol: 'file' })
      const times = []
      let last = p.playback.presented
      p.play()
      while (p.playback.currentTime < 1.3 && p.playback.state !== 'ended') {
        await new Promise(requestAnimationFrame)
        const { presented, currentTime } = p.playback
        if (presented !== last) times.push(currentTime)
        last = presented
      }
      p.pause()
      return times
    }, media.url + '/rare-damaged.ivf')
    const between = seen.filter((time) => time > 0.4 && time < 0.95)
    assert.deepEqual(between, [], 'Pictures of the next group came early')
    assert.ok(seen.some((time) => time > 0.95))
  }

  // A seek reads around its target, not everything before it.
  async function checkRecording(page) {
    const open = (url) => window.player.open(url, { protocol: 'file', software: true })
    await page.evaluate(open, media.url + '/rare-recording.ts')
    read = 0
    await page.evaluate(() => window.player.seek(50))
    await page.waitForFunction(() => {
      const { state, currentTime } = window.player.playback
      return state === 'paused' && Math.abs(currentTime - 50) < 0.05
    })
    await page.evaluate(() => window.player.play())
    await page.waitForFunction(() => window.player.playback.currentTime > 51)
    const { dropped } = await page.evaluate(() => {
      window.player.pause()
      return window.player.playback
    })
    assert.ok(dropped < 3, dropped + ' pictures dropped')
    assert.ok(read < recording.length / 2, `Read ${read} of ${recording.length} bytes for a seek`)
  }

  return async function checkFormats(page) {
    const loaded = []
    page.on('request', (req) => {
      const module = /\/(extra|av2)[^/]*\.wasm/.exec(req.url())?.[1]
      if (module) loaded.push(module)
    })
    await page.evaluate(async (base) => {
      const p = window.player
      p.volume = 0.2
      for (const [name, options] of [
        ['/movie.mp4', {}],
        ['/tracks.mkv', { software: true }],
        ['/audio-cover.mp3', { software: true }],
      ])
        await p.open(base + name, { protocol: 'file', ...options })
    }, media.url)
    assert.deepEqual(loaded, [], 'Common media loaded a module for rare formats')
    await page.click('#play')
    const av2 = []
    for (const [name, { still: shot, tone, extra, av2: modern }] of Object.entries(files)) {
      const result = await page
        .evaluate(
          async ([url, shown]) => {
            const p = window.player
            await p.open(url, { protocol: 'file' })
            const { duration, audioOnly } = p.playback
            const small = async (source) => {
              const image = await createImageBitmap(source)
              const context = new OffscreenCanvas(32, 24).getContext('2d')
              context.drawImage(image, 0, 0, 32, 24)
              return [...context.getImageData(0, 0, 32, 24).data]
            }
            let picture, difference
            if (!audioOnly) {
              await new Promise((resolve, reject) => {
                const timer = setTimeout(() => reject(Error('Seek timed out')), 6000)
                const stop = p.subscribe(({ state, currentTime }) => {
                  if (state !== 'paused' || Math.abs(currentTime - 1) > 0.05) return
                  clearTimeout(timer)
                  queueMicrotask(() => stop())
                  resolve()
                })
                p.seek(1)
              })
              picture = await small(await p.snapshot())
              const expected = shown && (await small(await (await fetch(shown)).blob()))
              difference =
                expected &&
                picture.reduce((sum, v, i) => sum + Math.abs(v - expected[i]), 0) / picture.length
              p.seek(0)
            }
            return { duration, audioOnly, picture, difference }
          },
          [media.url + '/rare-' + name, shot],
        )
        .catch((error) => {
          throw new Error(name + ': ' + error.message, { cause: error })
        })
      assert.ok(result.duration > 1, name + ' lasts ' + result.duration)
      if (shot) assert.ok(result.difference < 6, name + ' differs by ' + result.difference)
      if (modern) av2.push(result.picture)
      await page.evaluate(() => window.player.play())
      await page.waitForFunction(() => window.player.playback.currentTime > 0.4, null, {
        timeout: 6000,
      })
      if (tone !== undefined) {
        const heard = await page.evaluate(() => window.pitch?.() ?? null)
        if (tone && heard) assert.ok(Math.abs(heard - tone) < 8, name + ' sounds at ' + heard)
      }
      await page.evaluate(() => window.player.pause())
      assert.ok(!extra || loaded.includes('extra'), name + ' did not need the extra module')
    }
    assert.ok(loaded.includes('av2'))
    // The same packets in three containers give the same picture.
    const spread = Math.max(...av2[0].filter((_, i) => i % 4 < 3)) - Math.min(...av2[0])
    assert.ok(spread > 60, 'Blank AV2 picture')
    assert.deepEqual(av2[1], av2[0])
    assert.deepEqual(av2[2], av2[0])
    await checkDamage(page)
    await checkRecording(page)
    console.log('Passed AV2, rare formats, compressed tracks, music files and long sound blocks')
  }
}
