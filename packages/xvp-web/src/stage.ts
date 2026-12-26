import type { Output } from './audio-route'
import type { Player } from './player'
import type { StreamPlayer } from './streams'

/** What a group of controls knows about the player that it belongs to. */
export interface Stage {
  /** Plays files, and holds the sound of some streams. */
  readonly files: Player
  /** What plays now, which can be the same. */
  readonly active?: Player | StreamPlayer
  /** Whether a source is still on its way. */
  readonly opening: boolean
  /** Whether a section repeats. */
  readonly looping: boolean
  /** The element that shows the picture, unless XVP draws it. */
  readonly video?: HTMLVideoElement
  /** What the sound comes from. */
  readonly speaker: Output
  /** Throws once the player is destroyed. */
  assertOpen(): void
  seek(seconds: number): void
  wake(): void
}
