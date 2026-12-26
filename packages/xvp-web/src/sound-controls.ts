import { dialogue_crossfeed } from '../generated/xvp.js'
import type { AudioRoute } from './audio-route'
import { requestPolicy } from './requests'
import type {
  DynamicRange,
  EqualizerPreset,
  PlaybackSource,
  PlayerSound,
  RequestOptions,
  SilenceOptions,
  SpatialAudio,
  StereoMix,
  TrackLevel,
} from './sdk'
import { playbackSource } from './source'
import type { Stage } from './stage'
import { StreamPlayer } from './streams'

export class SoundControls implements PlayerSound {
  constructor(
    private readonly stage: Stage,
    private readonly route: AudioRoute,
  ) {}

  async setOutput(deviceId: string, options?: { pauseOnLoss?: boolean }) {
    const { stage } = this
    stage.assertOpen()
    if (stage.opening || !stage.active?.ready) throw new Error('Await open() first.')
    await this.route.select(stage.speaker, deviceId, options?.pauseOnLoss === true, () =>
      stage.active?.ready ? stage.speaker : undefined,
    )
    stage.files.calibrate(null)
    stage.wake()
  }

  setLatency(seconds: number | null) {
    const { stage } = this
    const { files } = stage
    stage.assertOpen()
    if (
      stage.opening ||
      stage.active !== files ||
      files.reversing ||
      !files.media?.video ||
      !files.sound?.audioDecoder
    )
      throw new Error('Open a managed file with video and audio first.')
    files.calibrate(seconds)
    stage.wake()
  }

  setDelay(seconds: number) {
    const { active, files } = this.stage
    this.stage.assertOpen()
    if (active instanceof StreamPlayer && active.browserFile)
      throw new Error('Browser file output cannot adjust audio delay.')
    files.setAudioDelay(seconds)
  }

  async setExternal(
    source: PlaybackSource | null,
    options: { requests?: RequestOptions; signal?: AbortSignal } = {},
  ) {
    const { stage } = this
    stage.assertOpen()
    if (stage.opening || stage.active !== stage.files)
      throw new Error('Open a managed video file first.')
    const file = source === null ? null : playbackSource(source)
    const url = file instanceof URL ? file : undefined
    await stage.files.setExternalAudio(
      file instanceof URL ? file.href : file,
      url ? requestPolicy(url, options.requests ?? {}) : undefined,
      options.signal,
    )
  }

  setMix(mix: StereoMix | null) {
    const { channels, files } = this.decoded()
    files.mix.stereo(channels, mix)
  }

  setDialogueBoost(db: number | null) {
    if (db === null) return this.setMix(null)
    const { channels, files } = this.decoded()
    if (channels !== 2) throw new Error('Dialogue boost requires stereo audio.')
    const x = Number.isFinite(db) ? dialogue_crossfeed(db) : undefined
    if (x === undefined) throw new RangeError('Choose a dialogue boost from 0 to 12 dB.')
    files.mix.stereo(2, { left: [1 - x, x], right: [x, 1 - x] })
  }

  setDynamicRange(settings: DynamicRange | null) {
    this.track().files.setDynamicRange(settings)
  }

  setSpatial(scene: SpatialAudio | null) {
    const { channels, files } = this.decoded()
    files.mix.spatial(channels, scene)
  }

  get spatialModel() {
    return this.stage.files.spatialModel
  }

  setLevel(level: TrackLevel | null) {
    const { files } = this.decoded()
    return files.mix.level(level, files.playing)
  }

  setPitch(semitones: number | null) {
    this.track().files.setPitch(semitones)
  }

  setEqualizer(value: EqualizerPreset | readonly number[]) {
    const { active, files } = this.stage
    this.stage.assertOpen()
    if (
      !active?.ready ||
      (active instanceof StreamPlayer && !active.managed && !active.usesWebAudio)
    )
      throw new Error('The active source does not use Web Audio.')
    files.equalizer.set(value)
  }

  openAnalyser(options?: AnalyserOptions) {
    this.stage.assertOpen()
    const { gain } = this.stage.files
    const node = new AnalyserNode(gain.context, options)
    gain.connect(node)
    let open = true
    return {
      node,
      close() {
        if (open) gain.disconnect(node)
        open = false
      },
    }
  }

  async skipSilence(options: SilenceOptions = {}) {
    const { stage } = this
    stage.assertOpen()
    if (stage.opening || stage.active !== stage.files || stage.looping)
      throw new Error('Open a managed file without section repeat first.')
    return stage.files.scanSilence(options, (target) => stage.seek(target))
  }

  /** A file whose sound XVP plays forward. */
  private track() {
    const { stage } = this
    stage.assertOpen()
    if (stage.active !== stage.files || stage.opening || stage.files.reversing)
      throw new Error('Open a managed audio track first.')
    return stage
  }

  /** A file whose sound XVP decodes. */
  private decoded() {
    const { stage } = this
    stage.assertOpen()
    const { sound } = stage.files
    const channels = sound?.audio?.channels
    if (stage.active !== stage.files || stage.opening || !channels || !sound.audioDecoder)
      throw new Error('Open a managed audio track first.')
    return { channels, files: stage.files }
  }
}
