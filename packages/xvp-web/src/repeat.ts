import type { Refresh } from './display'
import type { Player } from './player'
import type { StreamPlayer } from './streams'

type Source = Player | StreamPlayer
type Interval = { start: number; end: number }

/** Section repeat takes precedence over queue advance. The caller owns
 * caption synchronization and delegates transport changes to the source. */
export class SectionRepeat {
  private interval?: Interval

  constructor(private readonly seek: (time: number) => void) {}

  set(player: Source | undefined, range: Interval | null) {
    if (!range) {
      if (this.interval && player && 'setAudioEnd' in player) player.setAudioEnd()
      this.interval = undefined
      return
    }
    const { start, end } = range
    if (!player?.ready || player.live || !(start >= 0 && end > start && end <= player.duration))
      throw new RangeError('Use an increasing interval inside the current duration.')
    if ('setAudioEnd' in player) player.setAudioEnd(end)
    this.interval = { start, end }
    if (player.position < start || player.position >= end) this.seek(start)
  }

  get enabled() {
    return Boolean(this.interval)
  }
  /** Where to go back. */
  get end() {
    return this.interval?.end ?? Infinity
  }

  restoreAudioEnd(player: Player) {
    if (this.interval) player.setAudioEnd(this.interval.end)
  }

  tick(player: Source, refresh?: Refresh) {
    const loop = this.interval
    if (loop && player.playing && player.position >= loop.end) this.seek(loop.start)
    player.tick(refresh)
    if (loop && player.state === 'ended') {
      this.seek(loop.start)
      if (!player.playing) player.toggle()
    }
  }
}
