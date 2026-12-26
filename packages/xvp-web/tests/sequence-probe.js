// Capture digital output from the same muted meter graph in installed
// browsers and the packaged consumer. No sound reaches the device.
export async function preparePrograms(p = window.player, sequence = window.prepareAudioSequence) {
  await p.open(window.wave(2), { protocol: 'file' })
  const ctx = window.output.context
  const rate = ctx.sampleRate
  const module = URL.createObjectURL(
    new Blob(
      [
        `
      registerProcessor('samples',class extends AudioWorkletProcessor {
        constructor() {
          super()
          this.port.onmessage = () => {this.done = true}
        }
        process([planes]) {
          if (this.done) return false
          if (planes.length) this.port.postMessage(planes)
          return true
        }
      })`,
      ],
      { type: 'text/javascript' },
    ),
  )
  try {
    await ctx.audioWorklet.addModule(module)
  } finally {
    URL.revokeObjectURL(module)
  }
  const node = new AudioWorkletNode(ctx, 'samples')
  window.sampleNode = node
  window.output.connect(node)
  node.connect(ctx.destination)
  node.port.onmessage = ({ data }) => {
    if (window.record && window.record.length < 2048) window.record.push(data)
  }
  const input = async (level) => {
    const bytes = await window.wave(2).arrayBuffer()
    const view = new DataView(bytes)
    view.setUint32(24, rate, true)
    view.setUint32(28, rate * 4, true)
    for (let pos = 44; pos < bytes.byteLength; pos += 4) {
      view.setInt16(pos, level * 32768, true)
      view.setInt16(pos + 2, 8192, true)
    }
    return new Blob([bytes], { type: 'audio/wav' })
  }
  const one = { source: await input(0.5), start: 0.2, end: 0.6 }
  const two = { source: await input(-0.5), end: 0.4 }
  const rejected = async (promise) => {
    try {
      await promise
    } catch (e) {
      return e
    }
    throw Error('Accepted invalid sequence')
  }
  await rejected(sequence([one]))
  await rejected(sequence([one, two], { crossfade: 0.5 }))
  await rejected(sequence([one, { source: window.wave(1), end: 0.4 }]))
  const stop = new AbortController()
  const pending = sequence([one, two], { signal: stop.signal })
  stop.abort()
  if ((await rejected(pending)).name !== 'AbortError') throw Error('Sequence ignored cancellation')
  window.programs = []
  for (const crossfade of [0, 0.2]) {
    const clips = [{ ...one }, two]
    const ready = sequence(clips, { crossfade })
    clips[0].end = 1
    const program = await ready
    if (
      program.sampleRate !== rate ||
      program.starts[0] !== 0 ||
      program.starts[1] !== 0.4 - crossfade ||
      Math.abs(program.duration - (0.8 - crossfade)) > 1e-6 ||
      program.source.size > 32 * 1024 * 1024 ||
      !Object.isFrozen(program.starts)
    )
      throw Error('Wrong sequence timing')
    const bytes = await program.source.arrayBuffer()
    const pcm = new Float32Array(bytes, 56)
    const fade = crossfade * rate
    const end = rate * 0.4
    for (let frame = 0; frame < pcm.length / 2; frame++) {
      const sample =
        frame >= end ? -0.5 : frame < end - fade ? 0.5 : 0.5 - (frame - end + fade) / (fade - 1)
      if (!(Math.abs(pcm[frame * 2] - sample) <= 0.000001 && pcm[frame * 2 + 1] === 0.25))
        throw Error('Incorrect prepared sample ' + frame)
    }
    window.programs.push(program)
  }
  if (p.playback.currentTime !== 0 || p.playback.state !== 'paused' || p.playback.duration !== 6)
    throw Error('Preload disturbed existing playback')
}

export function verifyJoin(i, report) {
  const { sampleRate, duration } = window.programs[i]
  const left = [],
    right = []
  for (const [a, b] of window.record) {
    left.push(...a)
    right.push(...(b ?? new Float32Array(a.length)))
  }
  window.record = undefined
  const start = right.findIndex((x) => x > 0.125)
  const length = Math.round(duration * sampleRate)
  const join = Math.round(sampleRate * 0.4)
  const overlap = i ? Math.round(sampleRate * 0.2) : 0
  if (start < 0 || start + length > left.length) {
    report?.('short', start, length, left.length)
    throw Error('Short sequence ' + [start, length, left.length])
  }
  const failures = []
  for (let j = 0; j < length; j++) {
    const expected =
      j >= join ? -0.5 : j < join - overlap ? 0.5 : 0.5 - (j - join + overlap) / (overlap - 1)
    if (!(
      Math.abs(right[start + j] - 0.25) <= 0.00001 &&
      Math.abs(left[start + j] - expected) <= 0.00001
    )) {
      failures.push([j, expected, left[start + j], right[start + j]])
      if (failures.length >= 8) break
    }
  }
  const tail = right.slice(start + length).findIndex((x) => x !== 0)
  if (failures.length || tail >= 0) {
    if (failures.length) report?.('mismatch', start, ...failures[0])
    else report?.('tail', start, length, tail)
    throw Error(
      'Discontinuous sequence ' +
        JSON.stringify({ i, start, failures, blocks: window.blocks?.slice(0, 12) }),
    )
  }
  return length
}

export function stopSamples() {
  const node = window.sampleNode
  if (!node) return
  node.port.postMessage('stop')
  node.port.onmessage = null
  window.output.disconnect(node)
  node.disconnect()
  window.sampleNode = undefined
  window.programs = undefined
  window.record = undefined
}
