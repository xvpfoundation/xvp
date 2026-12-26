import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'

export function shaderSuite(media, yuv = false) {
  // Four unambiguous quadrants, with an independent timed marker
  // outside the sampled patches. Projection checks use off-axis views.
  const movie = execFileSync('ffmpeg', [
    '-v',
    'error',
    '-f',
    'lavfi',
    '-i',
    'color=red:s=480x240:r=24:d=6,drawbox=240:0:240:120:blue:t=fill,drawbox=0:120:240:120:lime:t=fill,drawbox=240:120:240:120:white:t=fill,drawbox=0:0:24:24:black:t=fill:enable=gte(t\\,1)',
    ...(yuv
      ? [
          '-vf',
          'scale=in_color_matrix=bt601:out_color_matrix=bt709,setparams=color_primaries=bt709:color_trc=iec61966-2-1:colorspace=bt709',
          '-colorspace',
          'bt709',
          '-color_primaries',
          'bt709',
          '-color_trc',
          'iec61966-2-1',
          '-c:v',
          'libx264',
          '-pix_fmt',
          'yuv420p',
        ]
      : ['-c:v', 'qtrle', '-pix_fmt', 'rgb24']),
    '-an',
    '-g',
    '24',
    '-movflags',
    'frag_keyframe+empty_moov',
    '-f',
    yuv ? 'mp4' : 'mov',
    '-',
  ])
  if (yuv) {
    const info = JSON.parse(
      execFileSync(
        'ffprobe',
        [
          '-v',
          'error',
          '-show_entries',
          'stream=color_space,color_transfer,color_primaries,color_range',
          '-of',
          'json',
          '-',
        ],
        { input: movie },
      ),
    )
    assert.deepEqual(info.streams, [
      {
        color_space: 'bt709',
        color_transfer: 'iec61966-2-1',
        color_primaries: 'bt709',
        color_range: 'tv',
      },
    ])
  }
  const path = yuv ? '/quadrants.mp4' : '/quadrants.mov'
  media.routes.set(path, (_, res) =>
    res.writeHead(200, { 'Content-Type': yuv ? 'video/mp4' : 'video/quicktime' }).end(movie),
  )
  return async (page) => {
    const route = await page.evaluate(async (url) => {
      const p = window.player
      p.volume = 0
      const body = await (await fetch(url)).blob()
      const file = new File([body], url.split('/').at(-1), { type: body.type })
      await p.open(file, { protocol: 'file' })
      const canvas = document.querySelector('canvas')
      const ctx = canvas.getContext('2d')
      const original = canvas.toDataURL()
      const opts = { width: 160, height: 80 }
      const expect = (x, y, target) => {
        const pixel = ctx.getImageData(x, y, 1, 1).data
        if (target.some((n, i) => Math.abs(n - pixel[i]) > 12))
          throw Error('Pixel ' + [x, y] + ' measured ' + pixel + ' expected ' + target)
      }
      const red = [255, 0, 0],
        green = [0, 255, 0],
        blue = [0, 0, 255],
        white = [255, 255, 255]
      expect(120, 60, red)
      expect(360, 60, blue)
      expect(120, 180, green)
      expect(360, 180, white)
      const get = HTMLCanvasElement.prototype.getContext
      const contexts = []
      HTMLCanvasElement.prototype.getContext = function (...args) {
        const result = get.apply(this, args)
        if (args[0] === 'webgl2' && result) {
          window.device = result
          contexts.push(result)
        }
        return result
      }
      const render = async (options) => {
        p.picture.setShader({ ...opts, ...options })
        await Promise.resolve()
        if (p.playback.filterFailed || canvas.width !== opts.width || canvas.height !== opts.height)
          throw Error('Shader failed or wrong size')
      }
      const refuse = async (options) => {
        const before = canvas.toDataURL()
        let rejected = false
        try {
          p.picture.setShader({ ...opts, ...options })
        } catch {
          rejected = true
        }
        await Promise.resolve()
        if (!rejected || canvas.toDataURL() !== before)
          throw Error('Invalid settings changed the output')
      }
      await render({ interpolation: 'nearest' })
      expect(40, 20, red)
      expect(120, 20, blue)
      expect(40, 60, green)
      expect(120, 60, white)
      for (const [layout, eye, top, bottom] of [
        ['side-by-side', 'left', red, green],
        ['side-by-side', 'right', blue, white],
        ['top-bottom', 'left', red, blue],
        ['top-bottom', 'right', green, white],
      ]) {
        await render({ stereo: { layout, eye } })
        expect(20, 20, top)
        expect(140, 60, bottom)
      }
      for (const [yaw, pitch, color] of [
        [-90, 45, red],
        [90, 45, blue],
        [-90, -45, green],
        [90, -45, white],
      ]) {
        await render({ panorama: { yaw, pitch, fieldOfView: 80 } })
        expect(80, 40, color)
      }
      await render({ panorama: { yaw: 180, pitch: 40, fieldOfView: 80 } })
      expect(60, 40, blue)
      expect(100, 40, red)
      if (contexts.length !== 1) throw Error('Rebuilt context during pan')
      const gl = contexts[0]
      const ext = gl.getExtension('WEBGL_debug_renderer_info')
      const name = ext ? gl.getParameter(ext.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER)
      await refuse({ width: 8192, height: 8192 })
      await refuse({ panorama: { yaw: 0, pitch: NaN, fieldOfView: 45 } })
      await refuse({ source: 'invalid GLSL' })
      await render({
        source: 'vec3 shade(vec3 rgb,vec2 uv,float time){return time>0.5?vec3(1.,1.,0.):rgb.bgr;}',
      })
      expect(40, 20, blue)
      expect(120, 20, red)
      const snap = await createImageBitmap(await p.snapshot())
      if (snap.width !== 480 || snap.height !== 240) throw Error('Snapshot resized')
      snap.close()
      window.getOriginalContext = get
      window.reference = original
      return [p.playback.decoder, name]
    }, media.url + path)
    await page.click('#play')
    await page.waitForFunction(() => window.player.playback.currentTime > 1.2, null, {
      timeout: 5000,
    })
    await page.evaluate(() => {
      const p = window.player
      p.pause()
      const ctx = document.querySelector('canvas').getContext('2d')
      const [r, g, b] = ctx.getImageData(40, 20, 1, 1).data
      if (r < 240 || g < 240 || b > 12 || p.playback.filterFailed)
        throw Error('Missing playback-time effect')
      window.device.getExtension('WEBGL_lose_context').loseContext()
    })
    await page.waitForFunction(() => window.player.playback.filterFailed, null, { timeout: 3500 })
    await page.evaluate(async () => {
      const canvas = document.querySelector('canvas')
      const p = window.player
      if (
        canvas.width !== 480 ||
        canvas.toDataURL() === window.reference ||
        p.playback.state !== 'paused'
      )
        throw Error('No current picture after context loss')
      const before = canvas.toDataURL()
      p.picture.setShader({ width: 640, height: 320 })
      await Promise.resolve()
      if (canvas.width !== 640 || p.playback.filterFailed) throw Error('Retry failed')
      p.picture.setShader(null)
      if (canvas.toDataURL() !== before) throw Error('Original picture changed')
      p.picture.setShader({ width: 640, height: 320 })
      HTMLCanvasElement.prototype.getContext = window.getOriginalContext
      if (window.device.isContextLost()) throw Error('Missing active device')
    })
    await page.evaluate(
      (url) => window.player.open(url, { protocol: 'dash' }),
      media.url + '/vod.mpd',
    )
    if (
      !(await page.evaluate(
        () => window.device.isContextLost() && !window.player.playback.filterFailed,
      ))
    )
      throw Error('Stale shader after replacement')
    console.log(
      'Passed WebGL scale, stereo eyes, 360 views, custom color, context loss and replacement',
      path,
      route,
    )
  }
}

// Woven RGB fields carry opposite colors and different row ramps.
// The fields swap colors after one second. A blended frame, a repeated
// field and an off-by-one scanline each have a different signature.
export function fieldSuite(media) {
  const width = 128
  const height = 64
  const pixels = Buffer.alloc(width * height * 3 * 48)
  for (let n = 0; n < 48; n++) {
    for (let y = 0; y < height; y++) {
      const row = (n * height + y) * width * 3
      const color = n < 24 === (y % 2 === 0) ? 0 : 2
      for (let x = 0; x < width; x++) pixels[row + x * 3 + color] = 48 + 3 * y
    }
  }
  const bytes = execFileSync(
    'ffmpeg',
    [
      '-v',
      'error',
      '-f',
      'rawvideo',
      '-pix_fmt',
      'rgb24',
      '-s',
      '128x64',
      '-r',
      '24',
      '-i',
      '-',
      '-c:v',
      'qtrle',
      '-vf',
      'setfield=tff',
      '-flags',
      '+ilme+ildct',
      '-field_order',
      'tt',
      '-g',
      '12',
      '-movflags',
      'frag_keyframe+empty_moov',
      '-f',
      'mov',
      '-',
    ],
    { input: pixels },
  )
  const order = execFileSync(
    'ffprobe',
    ['-v', 'error', '-show_entries', 'stream=field_order', '-of', 'csv=p=0', '-'],
    { input: bytes, encoding: 'utf8' },
  ).trim()
  assert.match(order, /^t[bt]$/)
  const decoded = execFileSync(
    'ffmpeg',
    ['-v', 'error', '-i', '-', '-f', 'rawvideo', '-pix_fmt', 'rgb24', '-'],
    { input: bytes, maxBuffer: pixels.byteLength + 65536 },
  )
  assert.ok(decoded.equals(pixels), 'Reference fields changed during encode')
  media.routes.set('/fields.mov', (_, res) =>
    res.writeHead(200, { 'Content-Type': 'video/quicktime' }).end(bytes),
  )
  return async (page) => {
    await page.evaluate(async (url) => {
      const p = window.player
      const data = await (await fetch(url)).blob()
      await p.open(new File([data], 'fields.mov'), { protocol: 'file', software: true })
      const canvas = document.querySelector('canvas')
      const context = canvas.getContext('2d')
      window.fieldRows = (field, second = false, nearest = false) => {
        if (canvas.width !== 128 || canvas.height !== 64 || p.playback.filterFailed)
          throw Error('Field output unavailable')
        const samples = context.getImageData(32, 0, 1, 64).data
        for (let y = 0; y < 64; y++) {
          const parity = field === 'top' ? 0 : field === 'bottom' ? 1 : y % 2
          let row = Math.max(parity, Math.min(62 + parity, y))
          if (nearest && row % 2 !== parity) row++
          const color = (parity === 0) !== second ? 0 : 2
          for (let c = 0; c < 3; c++) {
            const expected = c === color ? 48 + row * 3 : 0
            if (Math.abs(samples[4 * y + c] - expected) > 1)
              throw Error(
                'Incorrect field ' + [field, second, nearest, y, c, samples[4 * y + c], expected],
              )
          }
        }
      }
      window.fieldRows(null)
      const opts = { width: 128, height: 64 }
      for (const field of ['top', 'bottom']) {
        for (const interpolation of ['linear', 'nearest']) {
          p.picture.setShader({ ...opts, deinterlace: field, interpolation })
          await Promise.resolve()
          window.fieldRows(field, false, interpolation === 'nearest')
        }
      }
      try {
        p.picture.setShader({ ...opts, deinterlace: 'invalid' })
        throw Error('Invalid field accepted')
      } catch (e) {
        if (!(e instanceof TypeError)) throw e
      }
      window.fieldRows('bottom', false, true)
      p.seek(1.25)
    }, media.url + '/fields.mov')
    await page.waitForFunction(
      () =>
        window.player.playback.state === 'paused' &&
        Math.abs(window.player.playback.currentTime - 1.25) < 0.001,
      null,
      { timeout: 5000 },
    )
    await page.evaluate(async () => {
      window.fieldRows('bottom', true, true)
      window.player.picture.setShader(null)
      await Promise.resolve()
      window.fieldRows(null, true)
    })
    await page.click('#play')
    await page.waitForFunction(() => window.player.playback.currentTime > 1.5, null, {
      timeout: 4000,
    })
    await page.evaluate(async () => {
      window.player.picture.setShader({ width: 128, height: 64, deinterlace: 'top' })
      await Promise.resolve()
      window.fieldRows('top', true)
      window.player.pause()
    })
    console.log('Passed both woven fields, interpolation, paused seek and unprocessed playback')
  }
}

export function filmSuite(media) {
  const size = 128 * 64 * 3
  const pixels = Buffer.alloc(size * 48)
  for (let n = 0; n < 48; n++) pixels.fill(20 + 4 * n, n * size, (n + 1) * size)
  for (const order of ['top', 'bottom']) {
    const bytes = execFileSync(
      'ffmpeg',
      [
        '-v',
        'error',
        '-f',
        'rawvideo',
        '-pix_fmt',
        'rgb24',
        '-s',
        '128x64',
        '-r',
        '24',
        '-i',
        '-',
        '-vf',
        'telecine=pattern=23:first_field=' + order + ',format=rgb24',
        '-c:v',
        'qtrle',
        '-flags',
        '+ilme+ildct',
        '-g',
        '10',
        '-movflags',
        'frag_keyframe+empty_moov',
        '-f',
        'mov',
        '-',
      ],
      { input: pixels },
    )
    const encoded = execFileSync(
      'ffmpeg',
      ['-v', 'error', '-i', '-', '-f', 'rawvideo', '-pix_fmt', 'rgb24', '-'],
      { input: bytes, maxBuffer: 2e6 },
    )
    assert.equal(encoded.length, 60 * size)
    const pattern = [0, 0, 1, 1, 1, 2, 2, 3, 3, 3]
    for (let n = 0; n < 60; n++) {
      for (let y = 0; y < 64; y++) {
        const odd = order === 'top' ? y % 2 : 1 - (y % 2)
        const index = Math.floor(n / 5) * 4 + pattern[(n % 5) * 2 + odd]
        assert.equal(encoded[n * size + y * 384], 20 + index * 4)
      }
    }
    media.routes.set('/film-' + order + '.mov', (_, res) =>
      res.writeHead(200, { 'Content-Type': 'video/quicktime' }).end(bytes),
    )
  }
  return async (page) => {
    for (const field of ['top', 'bottom']) {
      await page.evaluate(
        async ({ url, order }) => {
          const p = window.player
          const data = await (await fetch(url)).blob()
          await p.open(new File([data], 'film.mov'), { protocol: 'file', software: true })
          const ctx = document.querySelector('canvas').getContext('2d')
          window.filmCheck = async (n, time = n / 24) => {
            const state = p.playback
            if (state.state !== 'paused' || Math.abs(state.currentTime - time) > 0.000002)
              throw Error('Incorrect film time ' + [n, state.state, state.currentTime])
            const samples = ctx.getImageData(32, 0, 1, 64).data
            for (let y = 0; y < 64; y++)
              if (Math.abs(samples[4 * y] - (20 + 4 * n)) > 1)
                throw Error('Incorrect film field ' + [order, n, y, samples[4 * y]])
          }
          try {
            p.picture.setInverseTelecine('unknown')
            throw Error('Accepted invalid field order')
          } catch (e) {
            if (!(e instanceof TypeError)) throw e
          }
          p.picture.setInverseTelecine(order + '-first')
        },
        { order: field, url: media.url + '/film-' + field + '.mov' },
      )
      const paused = () =>
        page.waitForFunction(() => window.player.playback.state === 'paused', null, {
          timeout: 5000,
        })
      await paused()
      await page.evaluate(async () => {
        const p = window.player
        await window.filmCheck(0)
        for (let n = 1; n < 48; n++) {
          const stop = performance.now() + 2000
          while (!p.stepFrame(1)) {
            if (performance.now() > stop)
              throw Error('No step at ' + [n, p.playback.state, p.playback.message])
            await new Promise((resolve) => setTimeout(resolve, 10))
          }
          await window.filmCheck(n)
        }
        if (p.stepFrame(1)) throw Error('Duplicate film frames')
        p.seek(0.1)
        p.seek(1.43)
      })
      await paused()
      await page.evaluate(async () => {
        await window.filmCheck(34, 1.43)
        if (!window.player.stepFrame(-1)) throw Error('No backward film step')
      })
      await paused()
      await page.evaluate(() => window.filmCheck(33))
      await page.click('#play')
      await page.waitForFunction(() => window.player.playback.currentTime > 1.6, null, {
        timeout: 4000,
      })
      await page.evaluate(() => {
        window.player.pause()
        window.player.picture.setInverseTelecine(null)
        window.player.seek(2 / 30 + 0.001)
      })
      await paused()
      await page.evaluate((order) => {
        const ctx = document.querySelector('canvas').getContext('2d')
        const rows = ctx.getImageData(32, 0, 1, 2).data
        if (rows[order === 'top' ? 0 : 4] !== 24 || rows[order === 'top' ? 4 : 0] !== 28)
          throw Error('Original fields not restored')
      }, field)
    }
    console.log('Passed both 2:3 field orders, 96 film frames, seek, step, playback and reset')
  }
}
