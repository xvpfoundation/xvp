import type { CaptionTimeline } from '../generated/xvp.js'
import type { SubtitleTrack } from './sdk'

/** Follows one track of subtitles. */
export interface TextReader {
  /** Aborted when the connection is over. */
  readonly signal: AbortSignal
  /** Why there is nothing to show, for a person. */
  readonly error: string
  /** What to show at a time. */
  update(time: number): CaptionTimeline | undefined
  /** When another timeline takes over, as of the last update. */
  readonly next: number
  /** Show texts this many seconds later than they say. */
  delay(seconds: number): void
  close(): void
}

/** Subtitles that a viewer can open. */
export interface TextPlan {
  /** The name of captions inside the picture. */
  readonly instreamId?: string
  open(delay: number, second: boolean): TextReader
  free?(): void
}

/** The subtitles of one connection. */
export class TextMenu {
  readonly tracks: SubtitleTrack[] = []
  readonly plans: TextPlan[] = []
  /** Changes with the texts. */
  revision = 0
  ready = false

  constructor(readonly signal: AbortSignal) {
    const close = () => {
      for (const plan of this.plans) plan.free?.()
      this.plans.length = this.tracks.length = 0
    }
    signal.addEventListener('abort', close, { once: true })
  }

  /** Follow a track. Texts appear this many seconds later than they should. */
  open(index: number, delay: number, second = false) {
    return this.plans[index]!.open(delay, second)
  }
}
