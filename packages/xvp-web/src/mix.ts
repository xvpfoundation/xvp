import { track_gain, valid_scene, valid_stereo } from '../generated/xvp.js'
import type { SpatialAudio, StereoMix, TrackLevel } from './sdk'

type ObjectPath = { channel: number; level: GainNode; panner: PannerNode; fallback?: PannerNode }

// A cold HRTF bank can initially silence its input or pass mono through
// unchanged. Neither is ready. Feed an off-axis tone to a separate panner
// and measure L minus R, behind a permanent zero gain. No user audio enters
// this probe and none of the probe signal can reach the player output.
function waitForFilters(context: AudioContext, output: GainNode, finish: (ready: boolean) => void) {
  const tone = context.createOscillator()
  tone.frequency.value = 2250
  const panner = context.createPanner()
  panner.positionX.value = -1
  panner.panningModel = 'HRTF'
  const split = context.createChannelSplitter(2)
  const inverse = context.createGain()
  inverse.gain.value = -1
  const meter = context.createAnalyser()
  meter.fftSize = 256
  const mute = context.createGain()
  mute.gain.value = 0
  mute.connect(output)
  meter.connect(mute)
  tone.connect(panner).connect(split)
  split.connect(meter, 0)
  split.connect(inverse, 1)
  inverse.connect(meter)
  const data = new Float32Array(meter.fftSize)
  let timer: number | undefined
  let stopped = false
  const stop = () => {
    if (stopped) return
    stopped = true
    clearTimeout(timer)
    context.removeEventListener('statechange', check)
    tone.stop()
    for (const node of [tone, panner, split, inverse, meter, mute]) node.disconnect()
  }
  const start = context.currentTime
  tone.start()
  tone.stop(start + 2)
  function check() {
    clearTimeout(timer)
    if (stopped || context.state !== 'running') return
    meter.getFloatTimeDomainData(data)
    const ready = data.some((sample) => Math.abs(sample) > 0.01)
    if (!ready && context.currentTime - start < 2) {
      timer = window.setTimeout(check, 10)
      return
    }
    stop()
    finish(ready)
  }
  context.addEventListener('statechange', check)
  timer = window.setTimeout(check, 10)
  return stop
}

/** One graph per player. Scheduled buffers keep the same input across edits. */
export class TrackMix {
  readonly input: GainNode
  private split?: ChannelSplitterNode
  private merged?: AudioNode
  private objects?: ObjectPath[]
  private cancelWarmup?: () => void
  spatialModel?: PanningModelType

  get active() {
    return Boolean(this.split || this.objects || this.input.gain.value !== 1)
  }

  constructor(
    private readonly context: AudioContext,
    private readonly output: GainNode,
  ) {
    this.input = context.createGain()
    this.input.connect(output)
  }

  level(value: TrackLevel | null, playing: boolean) {
    const db =
      value === null
        ? 0
        : 'gainDb' in value
          ? value.gainDb
          : Number.isFinite(value.targetLufs) && Number.isFinite(value.integratedLufs)
            ? value.targetLufs - value.integratedLufs
            : NaN
    const peak = value === null ? 1 : value.peak
    const gain = Number.isFinite(db) && Number.isFinite(peak) ? track_gain(db, peak) : undefined
    if (gain === undefined) throw new RangeError('Invalid track measurement.')
    const now = this.context.currentTime
    this.input.gain.cancelScheduledValues(now)
    if (playing) this.input.gain.setTargetAtTime(gain, now, 0.015)
    else this.input.gain.setValueAtTime(gain, now)
    return gain
  }

  stereo(channels: number, mix: StereoMix | null) {
    if (mix === null) return this.bypass()
    const { left, right } = mix
    const row = (values: readonly number[]) => {
      if (!Array.isArray(values) || values.length !== channels || channels > 8)
        throw new RangeError('Use one coefficient per input channel.')
      const result = new Float64Array(channels)
      for (let i = 0; i < channels; i++) {
        const gain = values[i]!
        if (!Number.isFinite(gain)) throw new RangeError('Use finite coefficients.')
        result[i] = gain
      }
      return result
    }
    const l = row(left)
    const r = row(right)
    if (!valid_stereo(channels, l, r))
      throw new RangeError('Each row needs a total absolute gain of at most one.')

    // Assemble the replacement before changing the audible route. The splitter
    // uses discrete input indices and the two mono buses sum independently.
    const split = this.context.createChannelSplitter(channels)
    const merged = this.context.createChannelMerger(2)
    for (const [out, gains] of [l, r].entries()) {
      for (const [channel, amount] of gains.entries()) {
        if (amount === 0) continue
        const node = this.context.createGain()
        node.gain.value = amount
        split.connect(node, channel)
        node.connect(merged, 0, out)
      }
    }
    this.route(split, merged)
  }

  spatial(channels: number, scene: SpatialAudio | null) {
    if (scene === null) return this.bypass()
    const { model = 'equalpower', objects } = scene
    if (
      (model !== 'equalpower' && model !== 'HRTF') ||
      !Array.isArray(objects) ||
      objects.length > 8
    )
      throw new RangeError('Invalid spatial model or object count.')
    // Copy and validate before touching the current route, including edits
    // to existing objects. A typed array alone would silently coerce strings.
    const values = new Float64Array(objects.length * 5)
    for (let i = 0; i < values.length / 5; i++) {
      const { channel, x, y, z, gain } = objects[i] ?? {}
      const row = [channel, x, y, z, gain]
      if (!row.every(Number.isFinite)) throw new RangeError('Use finite object parameters.')
      values.set(row, i * 5)
    }
    if (!valid_scene(channels, values))
      throw new RangeError('Check object channels, coordinates and total linear gain.')

    const current = this.objects
    if (
      current &&
      current.length * 5 === values.length &&
      current.every(
        ({ channel, panner }, i) => channel === values[i * 5] && panner.panningModel === model,
      )
    ) {
      // Preserve the convolution history when the host moves a source.
      const now = this.context.currentTime
      current.forEach(({ panner, level, fallback }, i) => {
        const offset = i * 5
        for (const node of [panner, fallback]) {
          if (!node) continue
          node.positionX.setValueAtTime(values[offset + 1]!, now)
          node.positionY.setValueAtTime(values[offset + 2]!, now)
          node.positionZ.setValueAtTime(values[offset + 3]!, now)
        }
        level.gain.setValueAtTime(values[offset + 4]!, now)
      })
      return
    }
    const split = this.context.createChannelSplitter(channels)
    const bus = this.context.createGain()
    const nodes: ObjectPath[] = []
    const filtered = this.context.createGain()
    const direct = this.context.createGain()
    if (model === 'HRTF') {
      filtered.gain.value = 0
      filtered.connect(bus)
      direct.connect(bus)
    }
    for (let i = 0; i < values.length; i += 5) {
      const channel = values[i]!
      const level = this.context.createGain()
      level.gain.value = values[i + 4]!
      const panner = this.context.createPanner()
      panner.panningModel = model
      panner.positionX.value = values[i + 1]!
      panner.positionY.value = values[i + 2]!
      panner.positionZ.value = values[i + 3]!
      split.connect(level, channel)
      level.connect(panner)
      const path: ObjectPath = { channel, panner, level }
      if (model === 'HRTF') {
        const fallback = this.context.createPanner()
        fallback.positionX.value = values[i + 1]!
        fallback.positionY.value = values[i + 2]!
        fallback.positionZ.value = values[i + 3]!
        level.connect(fallback).connect(direct)
        panner.connect(filtered)
        path.fallback = fallback
      } else panner.connect(bus)
      nodes.push(path)
    }
    this.route(split, bus)
    this.objects = nodes
    this.spatialModel = 'equalpower'
    if (model === 'HRTF') {
      this.cancelWarmup = waitForFilters(this.context, this.output, (ready) => {
        this.cancelWarmup = undefined
        if (!ready) {
          filtered.disconnect()
          for (const path of nodes) path.level.disconnect(path.panner)
          return
        }
        const now = this.context.currentTime
        for (const [gain, from, to] of [
          [direct.gain, 1, 0],
          [filtered.gain, 0, 1],
        ] as const) {
          gain.setValueAtTime(from, now)
          gain.linearRampToValueAtTime(to, now + 0.01)
        }
        this.spatialModel = 'HRTF'
        // Retire by the audio clock. A wall timer may fire during suspension.
        const tail = this.context.createConstantSource()
        tail.offset.value = 0
        tail.connect(direct)
        tail.onended = () => {
          this.cancelWarmup = undefined
          tail.disconnect()
          direct.disconnect()
          for (const path of nodes) {
            path.level.disconnect(path.fallback!)
            path.fallback = undefined
          }
        }
        tail.start()
        tail.stop(now + 0.02)
        this.cancelWarmup = () => {
          tail.onended = null
          tail.disconnect()
        }
      })
    }
  }

  private clearObjects() {
    this.cancelWarmup?.()
    this.cancelWarmup = undefined
    this.spatialModel = undefined
    this.objects = undefined
  }

  private route(split: ChannelSplitterNode, merged: AudioNode) {
    merged.connect(this.output)
    this.clearObjects()
    this.input.disconnect(this.split ?? this.output)
    this.merged?.disconnect()
    this.input.connect(split)
    this.split = split
    this.merged = merged
  }

  private bypass() {
    if (!this.split) return
    this.input.disconnect(this.split)
    this.merged?.disconnect()
    this.input.connect(this.output)
    this.clearObjects()
    this.split = undefined
    this.merged = undefined
  }

  reset() {
    this.bypass()
    this.input.gain.cancelScheduledValues(0)
    this.input.gain.value = 1
  }
}
