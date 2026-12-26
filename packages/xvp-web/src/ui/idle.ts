const PATIENCE = 2600

/** Hides the controls while nobody uses them. */
export class Idle {
  private timer?: number
  private until = 0
  private x = 0
  private y = 0

  constructor(
    private readonly stage: HTMLElement,
    /** Whether the controls have to stay. */
    private readonly busy: () => boolean,
    private readonly changed: () => void,
  ) {
    stage.addEventListener('pointermove', (event) => {
      // A browser also reports a move when the page moves under a resting pointer.
      if (event.pointerType === 'touch') return
      if (event.clientX === this.x && event.clientY === this.y) return
      this.x = event.clientX
      this.y = event.clientY
      this.show()
    })
    stage.addEventListener('pointerleave', (event) => {
      if (event.pointerType !== 'touch') this.show(500)
    })
    stage.addEventListener('focusin', () => this.show())
  }

  get shown() {
    return this.stage.classList.contains('shown')
  }

  show(patience = PATIENCE) {
    this.until = performance.now() + patience
    if (this.timer === undefined || patience < PATIENCE) this.wait(patience)
    this.set(true)
  }
  hide() {
    clearTimeout(this.timer)
    this.timer = undefined
    this.set(false)
  }
  close() {
    clearTimeout(this.timer)
  }

  private wait(patience: number) {
    clearTimeout(this.timer)
    this.timer = window.setTimeout(() => {
      this.timer = undefined
      const left = this.until - performance.now()
      if (left > 20) this.wait(left)
      else if (this.busy()) this.show()
      else this.hide()
    }, patience)
  }
  private set(shown: boolean) {
    if (shown === this.shown) return
    this.stage.classList.toggle('shown', shown)
    this.stage.classList.toggle('idle', !shown)
    this.changed()
  }
}
