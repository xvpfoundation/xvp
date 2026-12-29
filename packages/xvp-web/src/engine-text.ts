import type { BroadcastText, CaptionTimeline, StreamEngine } from '../generated/xvp.js'
import type { TextMenu, TextReader } from './text-menu'

/** How many stretches the engine expects to find here. */
const STRETCHES = 8

interface Stretch {
  from: number
  until: number
  /** Missing if it could not be loaded. */
  cues?: CaptionTimeline
}

/** The subtitles that the viewer chose. The engine decides what to load, and
 * this keeps what it handed over. */
export class EngineText implements TextReader {
  /** The newest comes last. */
  private stretches: Stretch[] = []
  private closed = false
  error = ''
  next = Infinity

  constructor(
    private readonly engine: StreamEngine,
    readonly signal: AbortSignal,
    private readonly index: number,
    private readonly second: boolean,
  ) {
    signal.addEventListener('abort', this.close, { once: true })
  }

  delay(seconds: number) {
    if (!this.closed) this.engine.subtitle(this.index, seconds, this.second)
  }

  readonly close = () => {
    if (this.closed) return
    this.closed = true
    this.signal.removeEventListener('abort', this.close)
    for (const { cues } of this.stretches) cues?.free()
    this.stretches = []
    if (!this.signal.aborted) this.engine.subtitle(undefined, 0, this.second)
  }

  take(from: number, until: number, cues?: CaptionTimeline) {
    if (this.closed) return cues?.free()
    const kept = this.stretches.filter((old) => old.until <= from || until <= old.from)
    kept.push({ from, until, cues })
    kept.splice(0, kept.length - STRETCHES)
    for (const old of this.stretches) if (!kept.includes(old)) old.cues?.free()
    this.stretches = kept
  }

  update(time: number) {
    const here = this.stretches.find(({ from, until }) => from <= time && time < until)
    const borders = this.stretches.flatMap(({ from, until }) => [from, until])
    this.next = Math.min(...borders.filter((border) => border > time))
    this.error = here && !here.cues ? 'Could not load the subtitle track.' : ''
    return here?.cues
  }
}

/** Captions inside the picture. The engine decodes them along with the media that
 * the output takes. */
export class BroadcastReader implements TextReader {
  private timeline?: CaptionTimeline
  private revision = -1
  readonly error = ''
  readonly next = Infinity

  constructor(
    private readonly captions: BroadcastText,
    private readonly menu: TextMenu,
  ) {
    menu.signal.addEventListener('abort', this.close, { once: true })
  }

  get signal() {
    return this.menu.signal
  }

  // Everything is here, so the time to look up is all that changes.
  delay() {}

  readonly close = () => {
    this.signal.removeEventListener('abort', this.close)
    this.timeline?.free()
    this.timeline = undefined
    this.revision = NaN
  }

  update() {
    if (this.revision !== this.menu.revision && !Number.isNaN(this.revision)) {
      this.timeline?.free()
      this.timeline = this.captions.snapshot()
      this.revision = this.menu.revision
    }
    return this.timeline
  }
}
