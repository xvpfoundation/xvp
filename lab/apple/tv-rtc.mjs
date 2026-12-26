// A single trusted fixture, with no user-supplied media or destination.
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { createServer } from 'node:http'
import { resolve as resolvePath } from 'node:path'
import { createInterface } from 'node:readline'
import { chromium } from '../web/browsers.mjs'
import { appleSimulator } from './apple-simulator.mjs'

// The generated canvas and tone go to a local sending peer. Only the
// receiving peer's negotiated tracks can enter the MPEG-TS transcode.
async function receive() {
  const tx = new RTCPeerConnection({ iceServers: [] })
  const rx = new RTCPeerConnection({ iceServers: [] })
  const canvas = document.createElement('canvas')
  canvas.width = 480
  canvas.height = 270
  const context = canvas.getContext('2d')
  const audio = new AudioContext()
  await audio.resume()
  const sink = audio.createMediaStreamDestination()
  const tone = audio.createOscillator()
  tone.frequency.value = 750
  tone.connect(sink)
  tone.start()
  const source = canvas.captureStream(24)
  source.addTrack(sink.stream.getAudioTracks()[0])
  const incoming = new MediaStream()
  const tracks = new Promise((resolve) => {
    rx.ontrack = ({ track }) => {
      incoming.addTrack(track)
      track.onunmute = () => {
        if (incoming.getTracks().length === 2 && incoming.getTracks().every((t) => !t.muted))
          resolve()
      }
    }
  })
  let start = 0
  function paint() {
    const elapsed = start ? performance.now() - start : 0
    const code = Math.floor(elapsed / 250)
    context.fillStyle = code % 2 ? '#f5cb5c' : '#16364b'
    context.fillRect(0, 0, 480, 270)
    for (let bit = 0; bit < 5; bit++) {
      context.fillStyle = code & (1 << bit) ? '#fff' : '#000'
      context.fillRect(bit * 24, 0, 24, 28)
    }
  }
  paint()
  setInterval(paint, 1000 / 30)
  for (const track of source.getTracks()) tx.addTrack(track, source)
  // Exchange complete descriptions locally. No public ICE or signaling service.
  async function connect(from, to, description) {
    await from.setLocalDescription(description)
    if (from.iceGatheringState !== 'complete')
      await new Promise((resolve) => {
        from.onicegatheringstatechange = () => {
          if (from.iceGatheringState === 'complete') resolve()
        }
      })
    await to.setRemoteDescription(from.localDescription)
  }
  await connect(tx, rx, await tx.createOffer())
  await connect(rx, tx, await rx.createAnswer())
  await tracks
  // Keep the receiver's audio clock running even in a headless browser.
  // Never send the synthetic tone to the speaker.
  const playout = document.createElement('audio')
  playout.muted = true
  playout.srcObject = incoming
  document.body.append(playout)
  await playout.play()
  const recorder = new MediaRecorder(incoming, { mimeType: 'video/webm;codecs=vp8,opus' })
  let writes = Promise.resolve()
  let pending = 0
  recorder.ondataavailable = ({ data }) => {
    if (!data.size) return
    if (++pending > 12 || data.size > 1024 * 1024) throw Error('Receiver backlog')
    writes = writes.then(async () => {
      const bytes = new Uint8Array(await data.arrayBuffer())
      let encoded = ''
      for (let i = 0; i < bytes.length; i += 8192)
        encoded += String.fromCharCode(...bytes.subarray(i, i + 8192))
      await window.writeMedia(btoa(encoded))
      pending--
    })
  }
  start = performance.now()
  recorder.start(100)
  window.reportPeer = async () => {
    const inbound = [...(await rx.getStats()).values()].filter((row) => row.type === 'inbound-rtp')
    return {
      state: rx.connectionState,
      audioState: audio.state,
      packets: inbound.find((r) => r.kind === 'audio')?.packetsReceived,
      frames: inbound.find((r) => r.kind === 'video')?.framesDecoded,
      samples: inbound.find((r) => r.kind === 'audio')?.totalSamplesReceived,
    }
  }
}

const target = appleSimulator('tvOS')
const pkg = resolvePath(process.argv[2] ?? 'packages/xvp-apple')
const browser = await chromium.launch({
  channel: 'chrome',
  args: ['--autoplay-policy=no-user-gesture-required'],
})
let child, transcoder, stats, error, timer
let relayClosed
let sent = 0
let closed = 0
const host = '127.0.0.1'
// This disposable pipe has no file to finalize. FFmpeg can keep waiting
// for input after SIGTERM, even after the response and browser have closed.
function stopRelay() {
  if (!transcoder) return
  transcoder.stdin.destroy()
  transcoder.stdout.destroy()
  if (transcoder.exitCode === null && !transcoder.signalCode && !transcoder.killed)
    transcoder.kill('SIGKILL')
}
function fail(reason) {
  if (error) return
  error = reason
  console.error(reason)
  child?.kill()
  stopRelay()
}
function interrupted(signal) {
  fail(Error('Relay interrupted by ' + signal))
}
const server = createServer(async (req, res) => {
  if (
    req.method !== 'GET' ||
    req.url !== '/webrtc.ts' ||
    req.headers.host !== host + ':' + server.address().port ||
    req.headers.origin ||
    req.headers['sec-fetch-site'] ||
    req.headers.cookie ||
    req.headers.authorization ||
    req.headers.range
  )
    return res.writeHead(403).end()
  if (transcoder) return res.writeHead(409).end()
  const ff = (transcoder = spawn(
    'ffmpeg',
    [
      '-nostdin',
      '-v',
      'error',
      '-protocol_whitelist',
      'pipe',
      '-f',
      'webm',
      '-analyzeduration',
      '300000',
      '-probesize',
      '65536',
      '-i',
      'pipe:0',
      '-map',
      '0:v:0',
      '-map',
      '0:a:0',
      '-vf',
      'fps=24',
      '-c:v',
      'libx264',
      '-preset',
      'ultrafast',
      '-tune',
      'zerolatency',
      '-g',
      '12',
      '-threads',
      '2',
      '-af',
      'aresample=async=1:first_pts=0',
      '-ar',
      '48000',
      '-c:a',
      'aac',
      '-muxdelay',
      '0',
      '-flush_packets',
      '1',
      '-f',
      'mpegts',
      'pipe:1',
    ],
    { stdio: ['pipe', 'pipe', 'inherit'] },
  ))
  relayClosed = new Promise((resolve) => ff.once('close', resolve))
  ff.once('error', fail)
  ff.once('exit', () => {
    if (!closed) fail(Error('Relay ended early'))
  })
  ff.stdin.on('error', (e) => {
    if (!closed) fail(e)
  })
  res.on('close', () => {
    closed++
    clearTimeout(timer)
    stopRelay()
  })
  res.writeHead(200, { 'Content-Type': 'video/mp2t', 'Cache-Control': 'no-store' })
  ff.stdout.pipe(res)
  timer = setTimeout(() => fail(Error('Relay deadline')), 20000)
  try {
    const page = await browser.newPage()
    page.on('pageerror', (e) => {
      if (!closed) fail(e)
    })
    await page.exposeFunction('writeMedia', async (chunk) => {
      if (closed) return
      const bytes = Buffer.from(chunk, 'base64')
      sent += bytes.length
      assert.ok(sent <= 16 * 1024 * 1024)
      await new Promise((ok, reject) => ff.stdin.write(bytes, (e) => (e ? reject(e) : ok())))
    })
    await page.evaluate(receive)
    while (!closed) {
      stats = await page.evaluate(() => window.reportPeer())
      await new Promise((resolve) => setTimeout(resolve, 200))
    }
  } catch (e) {
    if (!closed) fail(e)
  }
})
try {
  process.once('SIGINT', interrupted)
  process.once('SIGTERM', interrupted)
  server.listen(0, host)
  await once(server, 'listening')
  if (error) throw error
  child = spawn(
    'xcodebuild',
    [
      '-scheme',
      'XVP',
      '-destination',
      target.destination,
      '-derivedDataPath',
      resolvePath(pkg, '.build/tvos-network'),
      '-jobs',
      '3',
      '-parallel-testing-enabled',
      'NO',
      'SWIFT_TREAT_WARNINGS_AS_ERRORS=YES',
      '-only-testing:XVPTests/CodecTests/gatewayPeerPlayback()',
      'test',
    ],
    {
      cwd: pkg,
      env: { ...process.env, TEST_RUNNER_XVP_RTC_PORT: String(server.address().port) },
      stdio: ['ignore', 'pipe', 'inherit'],
      timeout: 180000,
    },
  )
  let passed = 0
  createInterface({ input: child.stdout }).on('line', (line) => {
    console.log(line)
    if (line.includes('Test gatewayPeerPlayback() passed after')) passed++
  })
  const [code] = await once(child, 'close')
  console.log('XVP PEER', browser.version(), stats, { sent, closed })
  if (error) throw error
  assert.equal(code, 0)
  assert.equal(passed, 1)
  assert.equal(closed, 1)
  assert.equal(stats?.state, 'connected')
  assert.ok(stats.frames >= 24 && stats.samples >= 48000)
} finally {
  clearTimeout(timer)
  child?.kill()
  closed = 1
  stopRelay()
  server.close()
  server.closeAllConnections()
  process.off('SIGINT', interrupted)
  process.off('SIGTERM', interrupted)
  await Promise.all([browser.close(), relayClosed])
}
