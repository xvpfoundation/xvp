// Runs in a real browser, including an installed Safari without WebDriver.
// Keep a single player and AudioContext across opens to exercise replacement.
import { createPlayer } from './index.js'
import { instrument } from './probe.mjs'

const connect = AudioNode.prototype.connect
const play = HTMLMediaElement.prototype.play
const lifetime = new AbortController()
const button = document.querySelector('button')
const status = document.querySelector('output')
let player, canvas, audioOnly, draws, stamp, block, nodes
const draw = CanvasRenderingContext2D.prototype.drawImage
const start = AudioBufferSourceNode.prototype.start
CanvasRenderingContext2D.prototype.drawImage = function (frame, ...args) {
  const result = draw.call(this, frame, ...args)
  if (frame instanceof VideoFrame && this.canvas === canvas) {
    stamp = frame.timestamp / 1e6
    draws++
  }
  return result
}
AudioBufferSourceNode.prototype.start = function (when = 0, offset = 0, ...args) {
  const result = start.call(this, when, offset, ...args)
  if (!audioOnly || !this.buffer) return result
  nodes++
  const rate = this.buffer.sampleRate
  const trim = Math.round(offset * rate)
  const samples = this.buffer.getChannelData(0).subarray(trim, trim + 1536)
  if (samples.length < 128) return result
  let energy = 0
  for (const value of samples) energy += value * value
  if (energy > (block?.energy ?? 0)) {
    // Rust is borrowing the transport while scheduling this node. Read
    // the media and audio clocks together once the callback has returned.
    const capture = { rate, energy, samples: Array.from(samples) }
    block = capture
    queueMicrotask(() => {
      if (capture === block)
        capture.time = player.playback.currentTime + when - this.context.currentTime
    })
  }
  return result
}

// An animation frame can remain pending indefinitely when a tab is hidden.
function nextFrame() {
  const { signal } = lifetime
  return new Promise((resolve, reject) => {
    signal.throwIfAborted()
    const id = requestAnimationFrame(() => {
      signal.removeEventListener('abort', cancel)
      resolve()
    })
    function cancel() {
      cancelAnimationFrame(id)
      reject(signal.reason)
    }
    signal.addEventListener('abort', cancel, { once: true })
  })
}

async function observe({ target, duration }) {
  const deadline = performance.now() + 7000
  const meter = window.meter
  const pcm = meter && new Float32Array(meter.fftSize)
  let peak = 0
  for (;;) {
    await nextFrame()
    const { state, currentTime, message } = player.playback
    if (state === 'error') throw Error(message)
    if (audioOnly && pcm) {
      meter.getFloatTimeDomainData(pcm)
      for (const level of pcm) peak = Math.max(peak, Math.abs(level))
    }
    const progress = currentTime - target >= Math.min(0.35, (duration - target) * 0.6)
    if (progress && (audioOnly ? peak > 0.001 && block : draws >= 2)) break
    if (state === 'ended' || performance.now() > deadline)
      throw Error(
        'No output at ' +
          target +
          's ' +
          JSON.stringify({ state, currentTime, peak, draws: draws }),
      )
  }
  player.pause()
  if (audioOnly) return { peak, nodes, ...block }
  // Canvas downsampling filters vary by engine. Average pixels explicitly
  // before comparing with the area-scaled FFmpeg reference.
  const { width, height } = canvas
  if (width < 16 || height < 12) throw Error('Reference needs at least 16×12 pixels')
  const rgba = canvas.getContext('2d').getImageData(0, 0, width, height).data
  const luma = Array(192).fill(0)
  const counts = Array(192).fill(0)
  for (let y = 0; y < height; y++) {
    const row = 16 * Math.floor((y * 12) / height)
    for (let x = 0; x < width; x++) {
      const bin = row + Math.floor((x * 16) / width)
      const at = (y * width + x) * 4
      luma[bin] += 0.299 * rgba[at] + 0.587 * rgba[at + 1] + 0.114 * rgba[at + 2]
      counts[bin]++
    }
  }
  const latency = meter?.context.outputLatency || meter?.context.baseLatency || 0
  return {
    luma: luma.map((v, i) => Math.min(255, v / counts[i])),
    latency,
    stamp: stamp,
    draws: draws,
    time: player.playback.currentTime,
  }
}

function reset() {
  block = stamp = undefined
  draws = nodes = 0
}

function release() {
  if (lifetime.signal.aborted) return
  lifetime.abort()
  window.removeEventListener('pagehide', release)
  button.onclick = null
  CanvasRenderingContext2D.prototype.drawImage = draw
  AudioBufferSourceNode.prototype.start = start
  AudioNode.prototype.connect = connect
  HTMLMediaElement.prototype.play = play
  delete window.prepareMeter
  delete window.videoMeter
  delete window.meter
  reset()
  try {
    player?.destroy()
  } finally {
    if (canvas) canvas.width = canvas.height = 0
    player = canvas = undefined
  }
}

async function bitmapSamples() {
  const image = () => document.querySelector('main [data-xvp-bitmap]')
  const wait = async (ready) => {
    const began = performance.now()
    for (;;) {
      const state = player.playback
      if (state.subtitleError || state.state === 'error')
        throw Error(state.subtitleError || state.message)
      if (ready(state)) return state.currentTime
      if (performance.now() - began > 5000) throw Error('Bitmap subtitle stalled')
      await nextFrame()
    }
  }
  const rows = []
  player.pause()
  for (const track of player.subtitles.list) {
    player.seek(1.45)
    await wait((s) => s.state === 'paused' && Math.abs(s.currentTime - 1.45) < 0.05)
    if (image()) throw Error('Previous subtitle remained')
    player.subtitles.select(track.index)
    const time = await wait(() => image())
    const bitmap = image()
    const bytes = bitmap.getContext('2d').getImageData(0, 10, 120, 1).data
    const samples = [15, 60, 100].flatMap((x) => Array.from(bytes.slice(x * 4, x * 4 + 4)))
    const { width, height } = bitmap
    player.play()
    const clearedAt = await wait((s) => s.currentTime >= 2.2)
    player.pause()
    rows.push({ codec: track.codec, time, width, height, samples, clearedAt, cleared: !image() })
    player.subtitles.select(null)
  }
  return rows
}

async function sample(file, bitmaps) {
  const started = performance.now()
  const probe = await player.probe(file, lifetime.signal)
  lifetime.signal.throwIfAborted()
  audioOnly = probe.audioOnly
  reset()
  await player.open(file, { protocol: 'file', software: true })
  lifetime.signal.throwIfAborted()
  const info = {
    codec: probe.codec,
    audioOnly,
    duration: probe.duration,
    fps: probe.fps,
    sound: probe.audio.length > 0,
    decoder: player.playback.decoder,
    openMs: Math.round(performance.now() - started),
  }
  const outputs = []
  for (const target of [0, info.duration * 0.55]) {
    if (target) {
      reset()
      const seek = performance.now()
      player.seek(target)
      for (;;) {
        await nextFrame()
        const { state, currentTime, message } = player.playback
        if (state === 'error') throw Error(message)
        if (state === 'paused' && Math.abs(currentTime - target) < 0.12) break
        if (performance.now() - seek > 10000) throw Error('Seek did not settle')
      }
      info.seekMs = Math.round(performance.now() - seek)
    }
    player.play()
    outputs.push(await observe({ ...info, target }))
  }
  return { info, outputs, subtitles: bitmaps ? await bitmapSamples() : undefined }
}

// A browser-only queue never allocates Web Audio. Prime a managed file
// before the Start gesture so resume() is synchronous with the click, even
// when the measured clip needs a fetch first. Never play or score this WAV.
async function prepareMeter() {
  if (window.meter) return
  const data = new Uint8Array(44 + 1600)
  const header = new DataView(data.buffer)
  const ascii = new TextEncoder()
  data.set(ascii.encode('RIFF'))
  data.set(ascii.encode('WAVEfmt '), 8)
  data.set(ascii.encode('data'), 36)
  header.setUint32(4, data.length - 8, true)
  header.setUint32(16, 16, true)
  header.setUint16(20, 1, true)
  header.setUint16(22, 1, true)
  header.setUint32(24, 8000, true)
  header.setUint32(28, 16000, true)
  header.setUint16(32, 2, true)
  header.setUint16(34, 16, true)
  header.setUint32(40, data.length - 44, true)
  await player.open(new Blob([data], { type: 'audio/wav' }), { protocol: 'file', software: true })
  if (!window.meter) throw Error('Missing managed audio meter')
}

async function run() {
  button.disabled = true
  const headers = { 'x-xvp-run': button.dataset.token }
  await window.meter.context.resume()
  let index = Number(button.dataset.index)
  const total = Number(button.dataset.total)
  let failed = Number(button.dataset.failed)
  while (index < total) {
    if (document.hidden) throw Error('Keep the tab visible and reload to continue.')
    const response = await fetch('/clip/' + index, { headers, signal: lifetime.signal })
    if (!response.ok) throw Error('Cannot read the next clip.')
    status.textContent =
      index +
      1 +
      ' / ' +
      total +
      ' · ' +
      decodeURIComponent(response.headers.get('x-xvp-name')) +
      ' · ' +
      failed +
      ' failed'
    let result, timeout
    let expired = false
    try {
      const file = await response.blob()
      result = await Promise.race([
        sample(file, response.headers.get('x-xvp-bitmaps') === '1'),
        new Promise((_, reject) => {
          timeout = setTimeout(() => {
            expired = true
            reject(Error('Clip watchdog expired'))
          }, 30000)
        }),
      ])
    } catch (error) {
      result = { error: error.message }
    } finally {
      clearTimeout(timeout)
      // Promise.race does not cancel the losing sample. Abort any probe,
      // pending open, animation callback or active decoder before reporting.
      if (expired) release()
      else player?.pause()
    }
    if (document.hidden) throw Error('Check interrupted. Reload to continue.')
    const saved = await fetch('/result/' + index, {
      method: 'POST',
      headers,
      body: JSON.stringify(result),
    })
    if (!saved.ok) throw Error('Cannot record the measurement.')
    const next = await saved.json()
    failed = next.failed
    index++
    if ((expired || next.retire) && index < total) {
      if (expired) status.textContent = 'Clip watchdog expired. Reload to continue.'
      button.textContent = 'Next batch'
      return
    }
  }
  status.textContent = total + ' checked · ' + failed + ' failed'
  button.textContent = 'Complete'
}
function stopped(error) {
  status.textContent = error.message
  button.textContent = 'Stopped'
}

try {
  instrument()
  player = await createPlayer(document.querySelector('main'))
  canvas = document.querySelector('main canvas')
  window.addEventListener('pagehide', release, { once: true })
  await prepareMeter()
  lifetime.signal.throwIfAborted()
  button.disabled = false
  button.onclick = () => run().finally(release).catch(stopped)
} catch (error) {
  release()
  stopped(error)
}
