const SLOP = 12
/** How long a second tap may take, and a finger may rest before it holds. */
const DOUBLE = 300
const HOLD = 500

type Side = 'back' | 'forward'
type Touch = { id: number; x: number; y: number; moved: boolean }

export interface Gestures {
  toggle(): void
  fullscreen(): void
  /** Show the controls, or hide them. */
  controls(): void
  skip(side: Side): void
  /** Play fast while the finger or the button stays down. Returns whether it does. */
  hurry(on: boolean): boolean
  /** Whether the player covers the whole screen. */
  whole(): boolean
  /** Fill the screen with the picture, or show all of it. */
  spread(on: boolean): void
  /** Whether this press only closed a menu. */
  dismissed(): boolean
}

/** What a press on the picture does.
 *
 * A mouse plays and pauses, and a double click fills the screen. A finger shows and hides the
 * controls, and skips with two taps at a side. On the whole screen it also swipes down to leave
 * and pinches to fill. Both hold to play fast. */
export class Surface {
  private readonly fingers = new Map<number, Touch>()
  private touched = false
  private holding?: number
  private hurried = false
  private pending?: number
  private last?: { side: Side; at: number }
  private spread = 0
  private pinched = false

  constructor(
    private readonly surface: HTMLElement,
    private readonly stage: HTMLElement,
    private readonly act: Gestures,
  ) {
    surface.addEventListener('pointerdown', (event) => this.down(event))
    surface.addEventListener('pointermove', (event) => this.move(event))
    surface.addEventListener('pointerup', (event) => this.up(event))
    surface.addEventListener('pointercancel', (event) => this.cancel(event))
    // The browser sends a click after a tap, and by then the controls lie under the finger. A tap
    // that shows them must not press one.
    surface.addEventListener(
      'touchend',
      (event) => {
        if (event.cancelable) event.preventDefault()
      },
      { passive: false },
    )
    surface.addEventListener('click', (event) => this.click(event))
    surface.addEventListener('dblclick', () => {
      if (!this.touched) act.fullscreen()
    })
    // A long press holds. It must not open the menu of a picture.
    surface.addEventListener('contextmenu', (event) => {
      if (this.touched) event.preventDefault()
    })
  }

  private down(event: PointerEvent) {
    this.touched = event.pointerType !== 'mouse'
    if (!this.touched && event.button) return
    const { pointerId: id, clientX: x, clientY: y } = event
    // A mouse that leaves the picture still has to let go of it.
    this.surface.setPointerCapture(id)
    this.fingers.set(id, { id, x, y, moved: false })
    clearTimeout(this.holding)
    if (this.fingers.size === 1) {
      this.pinched = false
      this.holding = window.setTimeout(() => (this.hurried = this.act.hurry(true)), HOLD)
    } else if (this.fingers.size === 2 && this.act.whole()) {
      this.pinched = true
      this.spread = this.distance()
    }
  }

  private move(event: PointerEvent) {
    const finger = this.fingers.get(event.pointerId)
    if (!finger) return
    const { clientX, clientY } = event
    if (this.pinched) {
      Object.assign(finger, { x: clientX, y: clientY, moved: true })
      if (this.fingers.size < 2 || !this.spread) return
      const ratio = this.distance() / this.spread
      if (ratio > 1.2 || ratio < 0.83) {
        this.act.spread(ratio > 1)
        this.spread = 0
      }
      return
    }
    const across = clientX - finger.x
    const down = clientY - finger.y
    if (!finger.moved && Math.hypot(across, down) < SLOP) return
    finger.moved = true
    clearTimeout(this.holding)
    if (this.touched && this.act.whole() && !this.hurried) this.drag(down)
  }

  private up(event: PointerEvent) {
    const finger = this.fingers.get(event.pointerId)
    this.fingers.delete(event.pointerId)
    clearTimeout(this.holding)
    if (!finger) return
    if (this.hurried) return this.calm()
    if (this.pinched || !this.touched) return
    if (finger.moved) {
      const down = event.clientY - finger.y
      this.drag(0)
      if (this.act.whole() && down > Math.min(120, this.surface.clientHeight / 4))
        this.act.fullscreen()
      return
    }
    if (!this.act.dismissed()) this.tap(event)
  }

  private cancel(event: PointerEvent) {
    this.fingers.delete(event.pointerId)
    clearTimeout(this.holding)
    this.drag(0)
    if (this.hurried) this.calm()
  }

  /** Back to the usual speed. The click that ends a long press does nothing else. */
  private calm() {
    this.act.hurry(false)
    setTimeout(() => (this.hurried = false))
  }

  private tap({ clientX }: PointerEvent) {
    clearTimeout(this.pending)
    const { left, width } = this.surface.getBoundingClientRect()
    const x = (clientX - left) / width
    const side = x < 0.35 ? 'back' : x > 0.65 ? 'forward' : undefined
    const now = performance.now()
    if (!side) {
      this.last = undefined
      return this.act.controls()
    }
    // Further taps go further. They may come a little later.
    if (this.last?.side === side && now < this.last.at) {
      this.last.at = now + 2 * DOUBLE
      return this.act.skip(side)
    }
    this.last = { side, at: now + DOUBLE }
    this.pending = window.setTimeout(() => this.act.controls(), DOUBLE)
  }

  private click(event: MouseEvent) {
    if (this.touched || this.hurried || event.button || this.act.dismissed()) return
    this.act.toggle()
  }

  private distance() {
    const [a, b] = [...this.fingers.values()]
    return a && b ? Math.hypot(a.x - b.x, a.y - b.y) : 0
  }

  /** Let the picture follow a finger that swipes it away. Fullscreen allows no `transform`. */
  private drag(down: number) {
    const { style } = this.stage
    if (down > 0) {
      style.transition = 'none'
      style.translate = `0 ${down.toFixed(1)}px`
      style.scale = String(Math.max(0.85, 1 - down / 2000))
    } else if (style.translate) {
      style.transition = 'translate 0.2s, scale 0.2s'
      style.translate = style.scale = ''
    }
  }
}
