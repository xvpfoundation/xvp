import { h, hide } from './dom'
import type { View } from './view'

/** How long a pointer rests before a tip shows. The next one follows at once. */
const REST = 450

/** Names the button under the pointer or the focus, together with its key. */
export class Tips {
  private timer?: number
  private button?: HTMLElement
  private left = 0

  constructor(
    private readonly view: View,
    /** Whether keys work, so that a tip can show them. */
    private readonly keys: () => boolean,
  ) {
    const { controls } = view
    controls.addEventListener('pointerover', (event) => {
      if (event.pointerType !== 'touch') this.find(event.target as Element)
    })
    controls.addEventListener('pointerleave', () => this.hide())
    controls.addEventListener('pointerdown', () => this.hide())
    controls.addEventListener('focusin', (event) => {
      const target = event.target as Element
      if (target.matches(':focus-visible')) this.find(target)
    })
    controls.addEventListener('focusout', () => this.hide())
  }

  hide() {
    clearTimeout(this.timer)
    if (this.button && !this.view.tip.hidden) this.left = performance.now()
    this.button = undefined
    hide(this.view.tip, true)
  }

  private find(target: Element) {
    const button = target.closest<HTMLElement>('button')
    if (button === this.button) return
    this.hide()
    if (!button || !this.view.controls.contains(button)) return
    this.button = button
    const soon = performance.now() - this.left < 300
    this.timer = window.setTimeout(() => this.show(button), soon ? 0 : REST)
  }

  private show(button: HTMLElement) {
    const { tip, stage, top } = this.view
    const text = button.dataset.tip ?? button.ariaLabel
    if (!text) return
    const { key } = button.dataset
    tip.replaceChildren(text, ...(key && this.keys() ? [h('kbd', {}, key)] : []))
    hide(tip, false)
    const area = stage.getBoundingClientRect()
    const box = button.getBoundingClientRect()
    const x = box.left + box.width / 2 - area.left - tip.offsetWidth / 2
    const y = top.contains(button)
      ? box.bottom - area.top + 6
      : box.top - area.top - tip.offsetHeight - 6
    const inside = Math.max(6, Math.min(area.width - tip.offsetWidth - 6, x))
    tip.style.transform = `translate(${inside.toFixed(1)}px, ${y.toFixed(1)}px)`
  }
}
