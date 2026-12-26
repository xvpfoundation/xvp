import type { Player } from './player'
import { StreamPlayer } from './streams'

/**
 * Keep the screen on while a canvas shows a moving picture. A video element
 * does this by itself. The browser drops the lock when the page is hidden, so
 * ask again when it returns.
 */
export class Awake {
  private lock?: WakeLockSentinel
  private wanted = false
  private asking = false

  update(player: Player | StreamPlayer) {
    const picture =
      player instanceof StreamPlayer
        ? !player.audioOnly && !player.videoElement
        : !!player.media?.video
    this.set(player.playing && picture)
  }

  release() {
    this.set(false)
  }

  private set(wanted: boolean) {
    if (this.wanted === wanted) return
    this.wanted = wanted
    if (wanted) {
      document.addEventListener('visibilitychange', this.request)
      return void this.request()
    }
    document.removeEventListener('visibilitychange', this.request)
    void this.lock?.release().catch(() => {})
    this.lock = undefined
  }

  private readonly request = async () => {
    if (!this.wanted || this.asking || document.hidden || !navigator.wakeLock) return
    if (this.lock && !this.lock.released) return
    this.asking = true
    try {
      const lock = await navigator.wakeLock.request('screen')
      if (this.wanted) this.lock = lock
      else await lock.release()
    } catch {
      // A low battery or the page's permission policy can refuse it.
    } finally {
      this.asking = false
    }
  }
}
