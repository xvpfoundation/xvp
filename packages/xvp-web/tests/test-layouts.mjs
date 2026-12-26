// Dialogue comes from the center channel. A device with two speakers has to play it
// whatever the layout of the file, and whichever decoder reads it.
import assert from 'node:assert/strict'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { encode } from './encode.mjs'

const PICTURE = 'testsrc2=size=160x120:rate=25:duration=3'
const TONE = 'aevalsrc=exprs=0.5*sin(2*PI*440*t):s=48000:d=3'
const CODECS = {
  ac3: ['3.0', '4.0', '5.1'],
  eac3: ['3.0', '4.0', '5.0', '5.1'],
  flac: ['3.0', '5.0', '5.1', '6.1', '7.1'],
  aac: ['3.0', '4.0', '5.0', '5.1', '7.1'],
  dca: ['5.0', '5.1'],
}

export function layoutSuite(media) {
  const dir = mkdtempSync(join(tmpdir(), 'xvp-layouts-'))
  const names = []
  for (const [codec, layouts] of Object.entries(CODECS))
    for (const layout of layouts) {
      const name = `layout-${codec}-${layout}.mkv`
      const file = join(dir, name)
      const map = ['-filter_complex', `[1:a]pan=${layout}|FC=c0[a]`, '-map', '0:v', '-map', '[a]']
      const sound = ['-c:a', codec, '-strict', '-2']
      const args = ['-f', 'lavfi', '-i', PICTURE, '-f', 'lavfi', '-i', TONE, ...map]
      encode([...args, '-c:v', 'vp8', ...sound, file])
      const data = readFileSync(file)
      media.routes.set('/' + name, (_, res) =>
        res.writeHead(200, { 'Content-Length': data.length }).end(data),
      )
      names.push(name)
    }
  rmSync(dir, { recursive: true })

  return async function checkLayouts(page) {
    await page.addInitScript(() => {
      const { connect } = AudioNode.prototype
      AudioNode.prototype.connect = function (to, ...rest) {
        if (to instanceof AudioDestinationNode) {
          // What two speakers get.
          const speakers = new GainNode(this.context, {
            channelCount: 2,
            channelCountMode: 'explicit',
          })
          window.meter = this.context.createAnalyser()
          connect.call(speakers, window.meter)
          connect.call(this, speakers)
        }
        return connect.call(this, to, ...rest)
      }
    })
    const modules = []
    page.on('request', (request) => {
      const name = /(ffmpeg|reader|decoders)[^/]*\.wasm/.exec(request.url())?.[1]
      if (name) modules.push(name)
    })
    await page.reload()
    await page.waitForFunction(() => window.player, null, { timeout: 10000 })
    const heard = {}
    async function play(name) {
      await page.evaluate(
        (url) => window.player.open(url, { protocol: 'file' }),
        media.url + '/' + name,
      )
      await page.click('#play')
      await page.waitForFunction(() => window.player.playback.currentTime > 0.8)
      heard[name] = await page.evaluate(() => {
        const samples = new Float32Array(window.meter.fftSize)
        window.meter.getFloatTimeDomainData(samples)
        const power = samples.reduce((sum, sample) => sum + sample * sample, 0) / samples.length
        return [Math.sqrt(power).toFixed(3), window.player.playback.decoder].join(' ')
      })
      await page.evaluate(() => window.player.pause())
    }
    const own = names.filter((name) => name.includes('ac3'))
    for (const name of own) await play(name)
    assert.deepEqual([...new Set(modules)], ['decoders'], 'AC-3 needs no FFmpeg')
    for (const name of names) if (!own.includes(name)) await play(name)
    // Half a wave at full level has a power of 0.125, and the center is played by both
    // speakers with half of it.
    const quiet = Object.entries(heard).filter(([, level]) => parseFloat(level) < 0.15)
    assert.deepEqual(quiet, [], JSON.stringify(heard, null, 1))
    for (const name of own) assert.match(heard[name], /XVP audio/, name)

    // FFmpeg takes over where the decoder cannot load.
    await page.route(/decoders[^/]*\.wasm/, (route) => route.abort())
    await page.reload()
    await page.waitForFunction(() => window.player, null, { timeout: 10000 })
    await play(own[0])
    // The meter rarely sees whole waves, so the level is not exact.
    assert.match(heard[own[0]], /^0\.2(49|50|51) .*WASM audio/)
    console.log('Passed dialogue on two speakers from ' + names.length + ' channel layouts')
  }
}
