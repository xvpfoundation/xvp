// Self-contained so Playwright can serialize the same probe that runs
// in the installed browser harness. The physical output stays muted.
export function installMeters() {
  const meters = []
  const connect = AudioNode.prototype.connect
  AudioNode.prototype.connect = function (target, ...ports) {
    if (target !== this.context.destination || !(this instanceof GainNode))
      return connect.call(this, target, ...ports)
    window.output = this
    const sink = this.context.createGain()
    sink.gain.value = 0
    connect.call(sink, target)
    const splitter = this.context.createChannelSplitter(2)
    // A stereo speaker destination duplicates mono. An unadapted
    // discrete splitter would instead report an empty right channel.
    const speakers = this.context.createGain()
    speakers.channelCount = 2
    speakers.channelCountMode = 'explicit'
    connect.call(this, speakers)
    speakers.connect(splitter)
    for (let i = 0; i < 2; i++) {
      const meter = this.context.createAnalyser()
      meter.fftSize = 4096
      splitter.connect(meter, i)
      connect.call(meter, sink)
      meters.push(meter)
    }
    return target
  }

  const frequency = (i) => 375 * (i + 1)
  window.wave = (count, delays = []) => {
    const rate = 48000
    const length = rate * 6
    const size = length * count * 2
    const data = new DataView(new ArrayBuffer(44 + size))
    const label = (offset, text) =>
      Array.from(text).forEach((c, i) => data.setUint8(offset + i, c.charCodeAt(0)))
    label(0, 'RIFF')
    data.setUint32(4, size + 36, true)
    label(8, 'WAVEfmt ')
    data.setUint32(16, 16, true)
    data.setUint16(20, 1, true)
    data.setUint16(22, count, true)
    data.setUint32(24, rate, true)
    data.setUint32(28, rate * 2 * count, true)
    data.setUint16(32, 2 * count, true)
    data.setUint16(34, 16, true)
    label(36, 'data')
    data.setUint32(40, size, true)
    for (let i = 0; i < length; i++)
      for (let c = 0; c < count; c++)
        data.setInt16(
          44 + (i * count + c) * 2,
          i < (delays[c] ?? 0) * rate
            ? 0
            : Math.round(8192 * Math.sin((2 * Math.PI * frequency(c) * i) / rate)),
          true,
        )
    return new File([data.buffer], 'tones.wav', { type: 'audio/wav' })
  }
  window.signal = async (label, left, right, hz = frequency) => {
    if (meters.length !== 2) throw Error('Missing output meters')
    const audio = meters[0].context
    const start = audio.currentTime
    const until = performance.now() + 3000
    while (audio.currentTime - start < 0.25) {
      if (performance.now() > until) throw Error('Audio clock stalled')
      await new Promise((resolve) => setTimeout(resolve, 20))
    }
    const levels = [[], []]
    for (const [channel, expected] of [left, right].entries()) {
      const samples = new Float32Array(meters[channel].fftSize)
      meters[channel].getFloatTimeDomainData(samples)
      for (const [tone, value] of expected.entries()) {
        let sine = 0
        let cosine = 0
        const step = (2 * Math.PI * hz(tone)) / audio.sampleRate
        for (let i = 0; i < samples.length; i++) {
          sine += Math.sin(i * step) * samples[i]
          cosine += Math.cos(i * step) * samples[i]
        }
        const amplitude = (2 * Math.hypot(sine, cosine)) / samples.length
        levels[channel].push(amplitude)
        if (
          !Number.isFinite(amplitude) ||
          (value !== null && Math.abs(amplitude - value * 0.25) > 0.008)
        )
          throw Error([label, channel, tone, amplitude, value * 0.25].join(' '))
      }
    }
    return levels
  }
  return () => {
    AudioNode.prototype.connect = connect
    return meters.length === 2
  }
}

// Run on a playing six-channel tone file. Check each decoded input independently.
export async function spatialTones(p = window.player) {
  const side = { channel: 5, x: -1, y: 0, z: 0, gain: 0.5 }
  const front = { channel: 2, x: 0, y: 0, z: -1, gain: 0.5 }
  const centre = 0.5 * Math.SQRT1_2
  p.sound.setSpatial({ objects: [side, front] })
  side.x = 1
  await window.signal('left', [0, 0, centre, 0, 0, 0.5], [0, 0, centre, 0, 0, 0])
  p.sound.setSpatial({ objects: [side, { ...front, z: -2 }] })
  for (const scene of [
    { objects: [] },
    { objects: [side, side] },
    { objects: [{ ...side, channel: 6 }] },
    { objects: [{ ...front, gain: 0.51 }, side] },
    { objects: [{ ...side, x: Infinity }] },
    { objects: [{ ...side, y: 1001 }] },
    { objects: [side], model: 'bad' },
  ]) {
    let rejected = false
    try {
      p.sound.setSpatial(scene)
    } catch (e) {
      rejected = e instanceof RangeError
    }
    if (!rejected) throw Error('Accepted invalid spatial data')
  }
  await window.signal(
    'move and attenuate',
    [0, 0, centre / 2, 0, 0, 0],
    [0, 0, centre / 2, 0, 0, 0.5],
  )
  const target = [0, 0, 0, 0, 0, null]
  for (const x of [-1, 1]) {
    p.sound.setSpatial({ model: 'HRTF', objects: [{ ...side, x }] })
    const [l, r] = await window.signal('binaural', target, target)
    const near = x === -1 ? l[5] : r[5],
      far = x === -1 ? r[5] : l[5]
    if (!(near > 0.02 && near > far * 1.1 && far > 0.001))
      throw Error('Binaural levels ' + [x, near, far, p.sound.spatialModel, p.playback.state])
  }
  const left = [1, 0, 0, 0, 0, 0],
    right = [0, 1, 0, 0, 0, 0]
  p.sound.setMix({ left, right })
  await window.signal('matrix', left, right)
}
