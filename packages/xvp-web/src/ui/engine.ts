import type { XvpPlayer } from '../sdk'
import { h } from './dom'

/** Safari starts sound only in the seconds after a tap. Loading the player, opening a video or
 * choosing a file can take longer than that. */
const APPLE = globalThis.navigator?.vendor?.startsWith('Apple')

let hinted = false
/** Load the WebAssembly of the engine beside its code, which would ask for it only afterwards. */
function hint() {
  // WebKit fetches the module again instead of reusing this preload.
  if (hinted || APPLE) return
  hinted = true
  const href = new URL('../../generated/xvp_bg.wasm', import.meta.url).href
  document.head.append(h('link', { rel: 'preload', as: 'fetch', crossorigin: '', href }))
}

/** Loads the SDK once somebody may need it, and makes the player. */
export class Engine {
  player?: XvpPlayer
  private loading?: Promise<XvpPlayer>
  /** What the sound of the player goes through. The player owns it once it is there. */
  private context?: AudioContext
  /** Whether a press has started that context. From then on it starts without one, too. */
  private unlocked = false
  private closed = false

  constructor(
    private readonly screen: HTMLElement,
    private readonly made: (player: XvpPlayer) => void,
  ) {}

  load() {
    return (this.loading ??= this.start().catch((error) => {
      // The next attempt loads again.
      this.loading = undefined
      throw error
    }))
  }

  private async start() {
    hint()
    const { createPlayer, preload } = await import('../sdk')
    // A tap while the engine loads can still bring its own running context.
    if (APPLE) await preload({ files: false })
    const player = await createPlayer(this.screen, { audioContext: this.context })
    if (this.closed) {
      player.destroy()
      throw new DOMException('The player is gone.', 'AbortError')
    }
    this.player = player
    this.made(player)
    return player
  }

  /** Let the sound start later. Call this while a press is handled. */
  unlock() {
    if (!APPLE || !navigator.userActivation?.isActive) return
    this.unlocked = true
    if (this.player && !this.context) return
    this.context ??= new AudioContext()
    if (this.context.state !== 'running') this.context.resume().catch(() => {})
  }
  /** Whether the browser lets sound start now. Most want the page to have been used before.
   * Safari wants a press, and a file that somebody drops is none. */
  get audible() {
    const { userActivation } = navigator
    if (!APPLE) return Boolean(userActivation?.hasBeenActive)
    return this.unlocked || Boolean(userActivation?.isActive)
  }

  close() {
    this.closed = true
    if (this.player) this.player.destroy()
    else this.context?.close().catch(() => {})
    this.player = this.context = undefined
    this.unlocked = false
  }
}
