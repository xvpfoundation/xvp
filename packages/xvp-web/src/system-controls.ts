import type { State, XvpPlayer } from './sdk'

// The document has one system transport. A second player takes ownership
// explicitly. Late frames and teardown from the previous owner are harmless.
export class SystemControls {
  private static owner?: SystemControls
  private readonly actions = new Set<MediaSessionAction>()
  private lastPosition = -1
  private lastRate = 0
  private lastDuration = 0
  private lastState?: State

  constructor(
    private readonly player: XvpPlayer,
    private readonly play: () => void,
    /** How many titles the queue has. */
    private readonly titles: () => number,
  ) {}

  /** Whether the page's media keys control this player. */
  get active() {
    return SystemControls.owner === this
  }

  enable(metadata: MediaMetadataInit) {
    if (!navigator.mediaSession?.setActionHandler || typeof MediaMetadata === 'undefined')
      return false
    const details = new MediaMetadata(metadata)
    if (SystemControls.owner !== this) {
      SystemControls.owner?.release()
      SystemControls.owner = this
      const player = this.player
      this.bind('play', this.play)
      this.bind('pause', () => player.pause())
      this.bind('seekbackward', ({ seekOffset }) => player.skip(-(seekOffset ?? 10)))
      this.bind('seekforward', ({ seekOffset }) => player.skip(seekOffset ?? 10))
      this.bind('seekto', ({ seekTime }) => {
        if (seekTime !== undefined) player.seek(seekTime)
      })
    }
    this.offerTitles()
    navigator.mediaSession.metadata = details
    return true
  }

  /** A system shows the buttons for other titles in place of those that skip, so a
   * single title has none. */
  private offerTitles() {
    const { queue } = this.player
    if (this.titles() > 1 === this.actions.has('nexttrack')) return
    if (this.titles() > 1) {
      this.bind('nexttrack', () => queue.next())
      this.bind('previoustrack', () => queue.previous())
    } else for (const action of ['nexttrack', 'previoustrack'] as const) this.unbind(action)
  }

  private unbind(action: MediaSessionAction) {
    if (this.actions.delete(action)) navigator.mediaSession.setActionHandler(action, null)
  }

  private bind(
    action: MediaSessionAction,
    run: (details: MediaSessionActionDetails) => void | Promise<boolean>,
  ) {
    try {
      navigator.mediaSession.setActionHandler(action, async (details) => {
        if (SystemControls.owner !== this) return
        try {
          await run(details)
        } catch (error) {
          if (
            SystemControls.owner === this &&
            !(error instanceof DOMException && error.name === 'AbortError')
          )
            reportError(error)
        }
      })
      this.actions.add(action)
    } catch (error) {
      // Supported commands differ by browser and OS.
      if (
        !(error instanceof TypeError) &&
        !(error instanceof DOMException && error.name === 'NotSupportedError')
      )
        throw error
    }
  }

  update(
    source: { state: State; position: number; duration: number; live: boolean },
    rate: number,
  ) {
    if (SystemControls.owner !== this) return
    this.offerTitles()
    this.publish(source.state, source.position, source.live ? 0 : source.duration, rate)
  }

  private publish(state: State, time: number, duration: number, rate: number) {
    const session = navigator.mediaSession
    const changed = this.lastState !== state
    if (changed) {
      session.playbackState =
        state === 'playing'
          ? 'playing'
          : state === 'paused' || state === 'ended'
            ? 'paused'
            : 'none'
      this.lastState = state
    }
    if (!session.setPositionState) return
    if (!Number.isFinite(duration) || duration <= 0 || !Number.isFinite(time)) {
      if (this.lastPosition >= 0) session.setPositionState()
      this.lastPosition = -1
      return
    }
    // The OS extrapolates between updates. Re-anchor after jumps, speed
    // changes and state transitions without an IPC call for every frame.
    const position = Math.min(duration, Math.max(time, 0))
    if (
      !changed &&
      rate === this.lastRate &&
      duration === this.lastDuration &&
      (position === this.lastPosition ||
        (state === 'playing' && position > this.lastPosition && position - this.lastPosition < 1))
    )
      return
    session.setPositionState({ position, duration, playbackRate: rate })
    this.lastPosition = position
    this.lastRate = rate
    this.lastDuration = duration
  }

  clear() {
    if (SystemControls.owner !== this) return
    navigator.mediaSession.metadata = null
    this.publish('idle', 0, 0, 1)
  }

  release() {
    if (SystemControls.owner !== this) return
    this.clear()
    SystemControls.owner = undefined
    for (const action of this.actions) this.unbind(action)
    this.lastState = undefined
  }
}
