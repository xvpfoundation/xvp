// MPEG-4 video, as Xvid and DivX made it, plays with XVP's own decoder. Browsers have none.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

const film = (size, rate = 25) => `testsrc2=size=${size}:rate=${rate}:duration=3`
const TONE = 'sine=frequency=440:sample_rate=48000:duration=3'
const FIELDS = 'interlace=scan=tff,setfield=tff'
const FILMS = {
  'between.mkv': [film('352x288'), 'null', '-vtag', 'xvid', '-bf', '2', '-mbd', '2'],
  'quarters.mp4': [film('352x288'), 'null', '-bf', '2', '-flags', '+mv4+qpel'],
  // After a seek, FFmpeg leaves out pictures between two others in such a film. With one
  // key picture it starts at the beginning, and there it does not.
  'fields.mp4': [film('352x288', 50), FIELDS, '-bf', '2', '-flags', '+ildct+ilme', '-g', '100'],
  'odd.mp4': [film('352x288'), 'scale=349:287,setsar=1', '-bf', '1'],
  'wide.mkv': [film('720x576'), 'setsar=64/45', '-bf', '2'],
  'wide.mp4': [film('720x576'), 'setsar=64/45', '-bf', '2'],
  'large.mp4': [film('1920x1080', 24), 'null', '-bf', '2'],
  // The file names the colors.
  'colors.mp4': [film('352x288'), 'setparams=range=pc:colorspace=bt709', '-bf', '2'],
}
// Vectors apart from the rest of a picture. XVP leaves that to FFmpeg.
const PARTS = [film('352x288'), 'null', '-data_partitioning', '1']

function encode(file, [input, filter, ...options], ...sound) {
  const args = ['-f', 'lavfi', '-i', input, ...sound, '-vf', filter, '-c:v', 'mpeg4']
  const quality = ['-q:v', '4', '-g', '25', '-threads', '1', ...options]
  execFileSync('ffmpeg', ['-v', 'error', '-nostdin', '-y', ...args, ...quality, file])
}

/** Put a bare stream into a file as it is. */
function wrap(input, file) {
  const copy = ['-f', 'm4v', '-r', '25', '-i', '-', '-c', 'copy', file]
  execFileSync('ffmpeg', ['-v', 'error', '-y', ...copy], { input })
}

// What a viewer sees at some moments, with its size, shape and colors, and how far that is
// from what the last call saw. Runs in the page.
async function see(times) {
  const p = window.player
  const seen = []
  for (const time of times) {
    p.seek(time)
    while (p.playback.state !== 'paused') {
      if (p.playback.state === 'error') throw Error(p.playback.message)
      await new Promise(requestAnimationFrame)
    }
    const image = await createImageBitmap(await p.snapshot())
    const { width, height } = image
    const context = new OffscreenCanvas(width, height).getContext('2d')
    context.drawImage(image, 0, 0)
    image.close()
    const { data } = context.getImageData(0, 0, width, height)
    seen.push({ width, height, data, at: p.playback.currentTime })
  }
  const last = window.looked
  window.looked = seen
  return seen.map(({ width, height, data, at }, i) => {
    let [most, sum] = [0, 0]
    const other = last?.[i]?.data ?? data
    for (let k = 0; k < data.length; k++) {
      const off = Math.abs(data[k] - other[k])
      most = Math.max(most, off)
      sum += off
    }
    return { size: width + 'x' + height, at, most, mean: sum / data.length }
  })
}

export function pictureSuite(media) {
  const dir = mkdtempSync(join(tmpdir(), 'xvp-pictures-'))
  const tone = ['-f', 'lavfi', '-i', TONE]
  const serve = (name, data = readFileSync(join(dir, name))) =>
    media.routes.set('/pictures-' + name, (_, res) =>
      res.writeHead(200, { 'Content-Length': data.length }).end(data),
    )
  for (const [name, made] of Object.entries(FILMS)) {
    encode(join(dir, name), made, ...tone, '-c:a', 'aac')
    serve(name)
  }
  encode(join(dir, 'parts.mp4'), PARTS)
  encode(join(dir, 'wavpack.mkv'), FILMS['between.mkv'], ...tone, '-c:a', 'wavpack')
  encode(join(dir, 'ac3.mkv'), FILMS['between.mkv'], ...tone, '-c:a', 'ac3')
  // The stream names its colors, and the file does not: the second version of the standard,
  // video, a full range, and three times BT.709. A note behind it makes room for that.
  const named = Buffer.from(readFileSync(join(dir, 'between.mkv')))
  const plain = named.indexOf(Buffer.from('b5a913', 'hex'))
  const note = named.indexOf('Lavc', plain)
  assert.ok(plain > 0 && note - plain < 40)
  named.copyWithin(plain + 7, plain + 3, note)
  named.write('b5911dc040405f', plain, 'hex')
  serve('named.mkv', named)
  // The second half needs what the header does not tell.
  const halves = [FILMS['between.mkv'], PARTS].map((half, at) => {
    const file = join(dir, at + '.m4v')
    encode(file, half, '-f', 'm4v')
    return readFileSync(file)
  })
  wrap(Buffer.concat(halves), join(dir, 'change.mkv'))
  for (const name of ['parts.mp4', 'wavpack.mkv', 'ac3.mkv', 'change.mkv']) serve(name)
  // Only the first packet describes the pictures. In the others, that is a note, and the
  // header of the file has a gap.
  const [once] = halves
  const layer = Buffer.from('00000120', 'hex')
  let copies = 0
  for (let at = once.indexOf(layer); (at = once.indexOf(layer, at + 4)) > 0; copies++)
    once[at + 3] = 0xb2
  assert.ok(copies)
  wrap(once, join(dir, 'silent.mkv'))
  const silent = Buffer.from(readFileSync(join(dir, 'silent.mkv')))
  const config = silent.indexOf(Buffer.from('63a2', 'hex'))
  assert.ok(config > 0 && silent[config + 2] > 0x80 && silent[config + 2] < 0xff)
  silent.set([0xec, 0x40, silent[config + 2] & 0x7f], config)
  serve('silent.mkv', silent)
  // Noise in the middle of the file costs some pictures, but not the film.
  const damaged = Buffer.from(readFileSync(join(dir, 'between.mkv')))
  for (let at = damaged.length >> 1; at < damaged.length * 0.7; at += 997) damaged[at] ^= 0x5a
  serve('damaged.mkv', damaged)
  const names = [...Object.keys(FILMS), 'named.mkv']
  rmSync(dir, { recursive: true })

  async function checkPictures(page) {
    const problems = []
    page.on('console', (message) => {
      if (/VideoFrame.*without.*clos/i.test(message.text())) problems.push(message.text())
    })
    const modules = []
    page.on('request', (request) => {
      const name = /(ffmpeg|reader|extra|decoders)[^/]*\.wasm/.exec(request.url())?.[1]
      if (name) modules.push(name)
    })
    const ready = async () => {
      await page.reload()
      await page.waitForFunction(() => window.player, null, { timeout: 10000 })
      await page.evaluate(() => (window.player.volume = 0))
      modules.length = 0
    }
    const open = (name, software = false) =>
      page.evaluate(
        async ([url, forced]) => {
          await window.player.open(url, { protocol: 'file', software: forced })
          return window.player.playback.decoder
        },
        [media.url + '/pictures-' + name, software],
      )
    const until = async (state, time = 0) => {
      const reached = ([wanted, from]) => {
        const now = window.player.playback
        return now.state === 'error' || (now.state === wanted && now.currentTime >= from)
      }
      const patience = { timeout: 15000 }
      await page.waitForFunction(reached, [state, time], patience).catch(() => {})
      const now = await page.evaluate(() => window.player.playback)
      const { currentTime, decoder, message } = now
      const found = JSON.stringify({ state: now.state, currentTime, decoder, message })
      assert.equal(now.state, state, found)
      assert.ok(currentTime >= time, found)
    }
    // Pauses on the way, however late this process would do it.
    const playTo = (time) =>
      page.evaluate(
        (enough) =>
          new Promise((resolve, reject) => {
            const p = window.player
            const stop = p.subscribe(({ state, currentTime, message }) => {
              if (state === 'error') reject(Error(message))
              if (state !== 'playing' || currentTime < enough) return
              queueMicrotask(() => {
                stop()
                p.pause()
                resolve()
              })
            })
            p.play()
          }),
        time,
      )
    const look = (times) => page.evaluate(see, times)

    await ready()
    const times = [0, 0.5, 1.01, 1.48, 2.2, 2.99]
    const own = {}
    for (const name of names) {
      const decoder = await open(name)
      assert.match(decoder, /^XVP video( \+ (WebCodecs|WASM audio))?$/, name)
      await page.evaluate(() => (window.looked = undefined))
      own[name] = await look(times)
      own[name].kept = await page.evaluateHandle(() => window.looked)
    }
    await page.evaluate(() => window.player.thumbnail(1.3, 160))
    await page.evaluate(() => window.player.seek(1))
    await until('paused', 1)
    await page.click('#play')
    await until('ended')
    assert.equal(await page.evaluate(() => window.player.playback.message), '')
    const platform = await page.evaluate(
      async () =>
        !!(
          await window.AudioDecoder?.isConfigSupported({
            codec: 'mp4a.40.2',
            sampleRate: 48000,
            numberOfChannels: 1,
          }).catch(() => undefined)
        )?.supported,
    )
    if (platform) assert.deepEqual([...new Set(modules)], ['decoders'], 'no FFmpeg')
    else console.log('This browser has no AAC decoder, so its sound needs FFmpeg.')

    for (const name of names) {
      assert.equal(await open(name, true), 'FFmpeg · WASM')
      await page.evaluate((kept) => (window.looked = kept), own[name].kept)
      const other = await look(times)
      for (const [i, { size, at, most, mean }] of other.entries()) {
        const where = `${name} at ${times[i]}: ${JSON.stringify([own[name][i], other[i]])}`
        assert.equal(size, own[name][i].size, where)
        assert.ok(Math.abs(at - own[name][i].at) < 0.001, where)
        // Decoders may round in ways of their own, by one or two in each sample.
        assert.ok(most <= 14 && mean < 1, where)
      }
    }

    // A file that takes the place of one which is still opening or seeking.
    await page.evaluate(
      async ([first, second]) => {
        const p = window.player
        for (const wait of [0, 5, 40, 150]) {
          const lost = p.open(first, { protocol: 'file' }).catch((error) => error.name)
          await new Promise((resolve) => setTimeout(resolve, wait))
          p.seek(2)
          await p.open(second, { protocol: 'file' })
          await lost
        }
      },
      [media.url + '/pictures-large.mp4', media.url + '/pictures-between.mkv'],
    )
    await playTo(0.4)
    const [first] = await look([1])
    assert.equal(first.size, '352x288')

    // Silent reverse playback has the same decoder.
    await page.evaluate(() => {
      const p = window.player
      window.names = new Set()
      const stop = p.subscribe((now) => now.reversing && window.names.add(now.decoder))
      window.reversed = p.playReverse().finally(stop)
    })
    assert.equal(await page.evaluate(() => window.reversed), true)
    assert.deepEqual(await page.evaluate(() => [...window.names]), ['XVP video'])

    assert.match(await open('damaged.mkv'), /^XVP video/)
    await page.click('#play')
    await until('ended')
    assert.match(await page.evaluate(() => window.player.playback.decoder), /^XVP video/)

    // Only the sound needs another decoder.
    await ready()
    assert.equal(await open('wavpack.mkv'), 'XVP video + WASM audio')
    await playTo(0.5)

    // FFmpeg takes over what the decoder does not know, also in the middle of a film.
    assert.equal(await open('parts.mp4'), 'FFmpeg · WASM')
    assert.equal(await open('change.mkv'), 'XVP video')
    await page.click('#play')
    await until('ended', 5)
    assert.equal(await page.evaluate(() => window.player.playback.decoder), 'FFmpeg · WASM')

    // It also does where the decoder cannot load.
    await page.route(/decoders[^/]*\.wasm/, (route) => route.abort())
    await ready()
    await open('between.mkv')
    await until('paused')
    const [picture] = await look([1])
    assert.equal(picture.size, '352x288')
    assert.doesNotMatch(await page.evaluate(() => window.player.playback.decoder), /XVP/)
    assert.ok(modules.includes('ffmpeg'))
    assert.deepEqual(problems, [])
    console.log('Passed MPEG-4 pictures without FFmpeg and the same with it')
  }

  // What must not stop a film: a decoder that falls silent, another player, a header that
  // comes late. And what must not pile up: pictures that nobody looks at yet.
  async function checkPictureTrouble(page) {
    await page.addInitScript(() => {
      // Nobody wants to wait as long as the player does before it gives up on a decoder.
      const { setTimeout } = window
      window.setTimeout = (run, time, ...rest) =>
        setTimeout(run, time === 20_000 ? 500 : time, ...rest)
      window.held = new Set()
      const { close } = VideoFrame.prototype
      VideoFrame.prototype.close = function () {
        window.held.delete(this)
        close.call(this)
      }
      window.decoders = new Set()
      window.Worker = class extends Worker {
        constructor(...args) {
          super(...args)
          this.addEventListener('message', ({ data }) => {
            if (!Array.isArray(data?.frames)) return
            window.decoders.add(this)
            for (const frame of data.frames) window.held.add(frame)
          })
        }
        vanish() {
          super.terminate()
        }
      }
      window.reach = async (player, wanted, time = 0) => {
        const begin = performance.now()
        for (;;) {
          const { state, currentTime, message, decoder } = player.playback
          if (state === wanted && currentTime >= time) return decoder
          if (state === 'error' || performance.now() > begin + 15000)
            throw Error(JSON.stringify({ wanted, time, state, currentTime, message }))
          await new Promise((resolve) => setTimeout(resolve, 5))
        }
      }
    })
    const start = async () => {
      await page.reload()
      await page.waitForFunction(() => window.player, null, { timeout: 10000 })
      await page.evaluate(() => {
        window.player.volume = 0
      })
    }
    await start()
    const base = media.url + '/pictures-'
    // Six pictures wait for the screen, and four behind them.
    const most = await page.evaluate(async (url) => {
      const { player, held, reach } = window
      const counts = []
      await player.open(url, { protocol: 'file' })
      for (const time of [0, 1, 1.9]) {
        player.seek(time)
        await reach(player, 'paused', time)
        await new Promise((resolve) => setTimeout(resolve, 400))
        counts.push(held.size)
      }
      return Math.max(...counts)
    }, base + 'large.mp4')
    assert.ok(most > 1 && most <= 10, `${most} pictures wait`)

    const late = await page.evaluate(async (url) => {
      const { player, reach } = window
      await player.open(url, { protocol: 'file' })
      player.seek(2)
      return reach(player, 'paused', 2)
    }, base + 'silent.mkv')
    assert.equal(late, 'XVP video', 'a header in the first packet counts for all')

    const both = await page.evaluate(
      async (urls) => {
        const { player, held, reach } = window
        const stage = document.body.appendChild(document.createElement('div'))
        const other = await window.createPlayer(stage)
        other.volume = 0
        await Promise.all([
          player.open(urls[0], { protocol: 'file' }),
          other.open(urls[1], { protocol: 'file' }),
        ])
        player.play()
        other.play()
        const sizes = []
        for (const time of [0.5, 2.5]) {
          const small = [player, other].map((one) => one.thumbnail(time, 160))
          for (const blob of await Promise.all(small))
            sizes.push((await createImageBitmap(blob)).height)
        }
        await Promise.all([reach(player, 'ended'), reach(other, 'ended')])
        other.stepFrame(-1)
        const last = [await reach(other, 'paused'), other.playback.currentTime]
        await other.destroy()
        stage.remove()
        await player.open(urls[1], { protocol: 'file' })
        player.seek(3)
        await reach(player, 'paused', 3)
        return { sizes, last, held: held.size }
      },
      [base + 'large.mp4', base + 'between.mkv'],
    )
    assert.deepEqual(both.sizes, [90, 131, 90, 131])
    assert.match(both.last[0], /^XVP video/)
    assert.ok(both.last[1] > 2.8 && both.last[1] < 3, JSON.stringify(both))
    assert.ok(both.held <= 2, JSON.stringify(both))

    // The system can take a worker away without a word.
    const next = await page.evaluate(async (url) => {
      const { player, decoders, reach } = window
      await player.open(url, { protocol: 'file' })
      await reach(player, 'paused')
      player.play()
      await reach(player, 'playing', 0.4)
      for (const worker of decoders) worker.vanish()
      return reach(player, 'ended')
    }, base + 'between.mkv')
    assert.match(next, /^(WASM|FFmpeg)/)

    // And a module may never arrive.
    await page.route(/decoders[^/]*\.wasm/, () => {})
    await start()
    const instead = await page.evaluate(async (url) => {
      const { player, reach } = window
      await player.open(url, { protocol: 'file' })
      await reach(player, 'paused')
      player.play()
      return reach(player, 'ended')
    }, base + 'ac3.mkv')
    assert.equal(instead, 'FFmpeg · WASM')
    console.log('Passed MPEG-4 pictures in trouble')
  }
  return { checkPictures, checkPictureTrouble }
}
