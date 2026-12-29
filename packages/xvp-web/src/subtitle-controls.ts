import { preferred_subtitles } from '../generated/xvp.js'
import type { Captions } from './captions'
import type { CaptionStyle, PlayerSubtitles } from './sdk'
import type { Stage } from './stage'
import { subtitleText } from './subtitle-text'

export class SubtitleControls implements PlayerSubtitles {
  constructor(
    private readonly stage: Stage,
    private readonly captions: Captions,
  ) {}

  get list() {
    return this.captions.tracks.map((track) => ({ ...track }))
  }

  get selected() {
    return this.captions.selected
  }

  get hasStyles() {
    return this.captions.hasStyles
  }

  get canLoadSecond() {
    return this.captions.canLoadSecond
  }

  get availableSecond() {
    return this.captions.availableSecond.map((track) => ({ ...track }))
  }

  get second() {
    return this.captions.second
  }

  selectSecond(index: number | null) {
    this.stage.assertOpen()
    this.captions.selectSecond(index, this.position)
  }

  loadSecond(document: string | ArrayBuffer | Uint8Array, encoding?: string, language?: string) {
    this.stage.assertOpen()
    this.captions.loadSecond(this.document(document, encoding, language), language)
  }

  preferred(languages: readonly string[], forced = false) {
    const { list } = this
    const sound = this.stage.active?.tracks.find(
      ({ kind, selected }) => kind === 'audio' && selected,
    )
    const place = preferred_subtitles(
      list.map(({ language }) => language),
      Uint8Array.from(list, (track) => Number(track.forced)),
      [...languages],
      forced,
      sound?.language ?? '',
    )
    return place === undefined ? undefined : list[place]
  }

  select(index: number | null) {
    this.stage.assertOpen()
    this.captions.select(index, this.position)
  }

  selectService(instreamId: string | null) {
    this.stage.assertOpen()
    if (instreamId === null) return this.select(null)
    const tracks = this.captions.tracks.filter(
      (track) => track.instreamId !== undefined && track.instreamId === instreamId,
    )
    if (!tracks.length) throw new RangeError('Unknown closed-caption service.')
    if (tracks.length > 1) throw new RangeError('Select a caption group by subtitle index.')
    this.select(tracks[0]!.index)
  }

  load(document: string | ArrayBuffer | Uint8Array | null, encoding?: string, language?: string) {
    this.stage.assertOpen()
    if (!this.stage.active?.ready) throw new Error('Await open() before loading subtitles.')
    if (document === null || typeof document === 'string')
      return this.captions.load(document, language)
    this.captions.load(this.document(document, encoding, language), language)
  }

  private document(
    document: string | Uint8Array | ArrayBuffer,
    encoding?: string,
    language?: string,
  ) {
    if (typeof document === 'string') return document
    const bytes = document instanceof Uint8Array ? document : new Uint8Array(document)
    const disc =
      bytes[0] === 0x50 &&
      bytes[1] === 0x47 &&
      (bytes[10] === 0x16 || bytes.subarray(0, 10).includes(0))
    return disc ? bytes : subtitleText(bytes, encoding, language)
  }

  setDelay(seconds: number) {
    this.stage.assertOpen()
    this.captions.delay(seconds, this.position)
  }

  setStyle(style: CaptionStyle) {
    this.stage.assertOpen()
    this.captions.style(style)
  }

  private get position() {
    return this.stage.active?.position ?? 0
  }
}
