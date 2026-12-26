// Check a genuinely hidden Chrome tab. Playwright's focus emulation kept
// both tabs visible. Use a private Chrome process with a pipe, no external
// debugging port and no switches disabling background timer throttling.
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { spawn, execFileSync } from 'node:child_process'
import { once } from 'node:events'
import { mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { serve } from '../shared/server.mjs'
import { installMeters } from '../../packages/xvp-web/tests/tone-probe.js'

const executable =
  process.env.XVP_CHROME ?? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'
if (!process.env.XVP_PACK_DIR) throw Error('Set XVP_PACK_DIR to the local package directory.')
const { version } = JSON.parse(readFileSync('packages/xvp-web/package.json', 'utf8'))
const archive = join(process.env.XVP_PACK_DIR, 'xvp-web-' + version + '.tgz')
console.log('Archive', createHash('sha256').update(readFileSync(archive)).digest('hex'))
const root = mkdtempSync(join(tmpdir(), 'xvp-tab-'))
try {
  execFileSync('tar', ['-xzf', archive, '-C', root, 'package/index.js', 'package/assets'])
  const files = ['index.js', ...readdirSync(join(root, 'package/assets')).map((s) => 'assets/' + s)]
  const { base, server } = await serve(0, {
    mediaOnly: true,
    extraFiles: files.map((s) => ['/bench/' + s, join(root, 'package', s)]),
    installed: (_, res) =>
      res.writeHead(200, { 'Content-Type': 'text/html' }).end(
        `<!DOCTYPE html><title>XVP · Muted background check</title><main style="width:480px;height:270px;position:relative"></main>
<script type="module">
import {createPlayer} from "/bench/index.js"
window.player=await createPlayer(document.querySelector("main"))
</script>`,
      ),
  })
  try {
    await run(base, join(root, 'profile'))
  } finally {
    server.closeAllConnections()
    server.close()
  }
} finally {
  rmSync(root, { recursive: true, force: true })
}

async function run(base, user) {
  const proc = spawn(
    executable,
    [
      '--user-data-dir=' + user,
      '--no-first-run',
      '--no-default-browser-check',
      '--mute-audio',
      '--headless',
      '--remote-debugging-pipe',
      'about:blank',
    ],
    { stdio: ['ignore', 'ignore', 'ignore', 'pipe', 'pipe'] },
  )
  await once(proc, 'spawn')
  const closed = once(proc, 'exit')
  const pending = new Map()
  let index = 0,
    buffer = ''
  proc.stdio[4].setEncoding('utf8').on('data', (data) => {
    const messages = (buffer + data).split('\0')
    buffer = messages.pop()
    for (const message of messages) {
      const { id, error, result } = JSON.parse(message)
      pending.get(id)?.(result, error)
    }
  })
  function rpc(method, params = {}, sessionId) {
    return new Promise((resolve, reject) => {
      const id = ++index
      const timer = setTimeout(() => {
        pending.delete(id)
        reject(Error('Timeout ' + method))
      }, 10000)
      pending.set(id, (result, error) => {
        clearTimeout(timer)
        pending.delete(id)
        if (error) reject(Error(error.message))
        else resolve(result)
      })
      proc.stdio[3].write(JSON.stringify({ id, method, params, sessionId }) + '\0')
    })
  }
  try {
    const browser = await rpc('Browser.getVersion')
    console.log(browser.product)
    const { targetId } = await rpc('Target.createTarget', { url: base + '/installed' })
    const { sessionId } = await rpc('Target.attachToTarget', { targetId, flatten: true })
    const page = {
      async evaluate(fn) {
        const { exceptionDetails, result } = await rpc(
          'Runtime.evaluate',
          {
            expression: '(' + fn + ')()',
            awaitPromise: true,
            returnByValue: true,
            userGesture: true,
          },
          sessionId,
        )
        if (exceptionDetails) throw Error(result.description || exceptionDetails.text)
        return result.value
      },
      async waitForFunction(fn) {
        const deadline = Date.now() + 7000
        while (!(await this.evaluate(fn))) {
          if (Date.now() > deadline) throw Error('Timeout ' + fn)
          await sleep(25)
        }
      },
    }
    await page.waitForFunction(() => !!window.player && document.visibilityState === 'visible')
    await page.evaluate(installMeters)
    await page.evaluate(async () => {
      const p = window.player
      p.volume = 0
      await p.open(window.wave(2), { protocol: 'file' })
      const output = window.output
      if (!output) throw Error('No muted meter')
      const ctx = output.context
      if (ctx.sampleRate !== 48000) throw Error('This probe requires 48 kHz audio.')
      const module = URL.createObjectURL(
        new Blob(
          [
            `registerProcessor('tap',class extends AudioWorkletProcessor{process([input]){
// At 48 kHz the two tones have exactly one and two cycles per block.
const peaks=input.map((a,i)=>{
let real=0,imag=0
for(let n=0;n<a.length;n++){
const angle=(i+1)*n*2*Math.PI/128
real+=a[n]*Math.cos(angle)
imag+=a[n]*Math.sin(angle)
}
return 2*Math.hypot(real,imag)/128
})
this.port.postMessage([currentFrame,...peaks])
return true
}})`,
          ],
          { type: 'text/javascript' },
        ),
      )
      try {
        await ctx.audioWorklet.addModule(module)
      } finally {
        URL.revokeObjectURL(module)
      }
      const tap = new AudioWorkletNode(ctx, 'tap')
      output.connect(tap)
      tap.connect(ctx.destination)
      window.samples = []
      tap.port.onmessage = ({ data }) => window.samples.push(data)
      window.events = []
      document.addEventListener('visibilitychange', () =>
        window.events.push([
          document.visibilityState,
          ctx.currentTime,
          p.playback.currentTime,
          performance.now(),
        ]),
      )
      p.volume = 1
    })
    const restore = process.argv.includes('--restore')
    if (restore)
      await page.evaluate(() => {
        window.historyFailures = []
        window.stopSaving = window.player.navigation.autoSave('viewer', 'tone', (e) =>
          window.historyFailures.push(e.name),
        )
      })
    await page.evaluate(() => window.player.play())
    await page.waitForFunction(() => window.player.playback.currentTime > 0.6)
    const other = await rpc('Target.createTarget', { url: 'about:blank' })
    await rpc('Target.activateTarget', other)
    await sleep(3000)
    await rpc('Target.activateTarget', { targetId })
    await sleep(400)

    if (restore) {
      await page.evaluate(() => window.stopSaving())
      assert.deepEqual(await page.evaluate(() => window.historyFailures), [])
    }
    const { events, samples, position, state } = await page.evaluate(async () => {
      const { player } = window
      const { currentTime, state: phase } = player.playback
      player.pause()
      await player.shutdown()
      return { events: window.events, samples: window.samples, position: currentTime, state: phase }
    })
    assert.deepEqual(
      events.map((e) => e[0]),
      ['hidden', 'visible'],
    )
    const [hidden, visible] = events
    const start = Math.round(hidden[1] * 48000)
    const end = Math.round(visible[1] * 48000)
    const blocks = samples.filter(([frame]) => frame >= start && frame < end)
    const silent = blocks.filter(([, a, b]) => !(a > 0.01 && b > 0.01)).length
    const bad = blocks.filter(([, a, b]) => ![a, b].every((v) => Math.abs(v - 0.25) < 0.008)).length
    const elapsed = (visible[3] - hidden[3]) / 1000
    console.log(
      JSON.stringify({ events, position, state, elapsed, blocks: blocks.length, silent, bad }),
    )
    assert.ok(elapsed >= 2.9)
    assert.ok(Math.abs((end - start) / 48000 - elapsed) < 0.05)
    assert.ok(Math.abs(visible[2] - hidden[2] - elapsed) < 0.05)
    assert.equal(state, 'playing')
    assert.ok(position > visible[2] + 0.25)
    assert.equal(blocks.length * 128, end - start)
    for (const [i, [at]] of blocks.entries()) assert.equal(at, start + i * 128)
    assert.equal(silent, 0)
    assert.equal(bad, 0)
    if (restore) {
      // Reopen in a fresh document. No pause, interval or pagehide write
      // can supply the record because observation stopped before teardown.
      await rpc('Page.reload', {}, sessionId)
      await page.waitForFunction(() => !!window.player && !window.stopSaving)
      await page.evaluate(installMeters)
      assert.equal(
        await page.evaluate(async () => {
          const p = window.player
          p.volume = 0
          await p.open(window.wave(2), { protocol: 'file' })
          return p.navigation.restore('viewer', 'tone')
        }),
        true,
      )
      await page.waitForFunction(() => window.player.playback.state === 'paused')
      const resumed = await page.evaluate(() => window.player.playback.currentTime)
      console.log('Restored', resumed, 'hidden at', hidden[2])
      assert.ok(Math.abs(resumed - hidden[2]) < 0.02)
      await page.evaluate(() => window.player.shutdown())
    }
  } finally {
    if (proc.exitCode === null) proc.kill('SIGTERM')
    await closed
  }
}
