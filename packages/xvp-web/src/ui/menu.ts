import { h, icon } from './dom'
import type { IconName } from './icons'
import type { SettingsItem } from './player'
import type { View } from './view'
import type { Words } from './words'

/** A row as the player's own pages write it. */
export interface Row extends SettingsItem {
  symbol?: IconName
  /** A line above it. */
  apart?: boolean
}
export type Page = { title: string; rows: Row[] }

const role = (row: Row) =>
  row.checked === undefined ? 'menuitem' : row.toggle ? 'menuitemcheckbox' : 'menuitemradio'

/**
 * The settings menu. It is a popover, so it stays above the picture in fullscreen, closes on
 * Escape or the back button, and never gets cut off by the page. It opens beside its button.
 * On a phone it is a sheet under the thumb, or beside the picture when the phone lies on its
 * side.
 */
export class Menu {
  private readonly pages: { build: () => Page; at: number; scroll: number }[] = []
  private readonly panel = h('div', { class: 'panel', role: 'menu' })
  private rows = h('div', { class: 'rows' })
  private sheet = false
  /** Whether the current press closed the menu. It should do nothing else. */
  dismissed = false
  /** The button that opened it, and whether the viewer uses the keyboard. */
  private opener: HTMLElement
  private typed = false
  private away = false

  constructor(
    private readonly view: View,
    private readonly words: () => Words,
    private readonly root: () => Page,
    private readonly changed: () => void,
  ) {
    const { menu, settings } = view
    this.opener = settings
    menu.append(this.panel)
    let first: HTMLElement | undefined
    menu.addEventListener('beforetoggle', (event) => {
      if ((event as ToggleEvent).newState !== 'open') {
        this.typed = Boolean(menu.querySelector(':focus-visible'))
        // A quick reopen can coalesce the two toggle events.
        this.pages.length = 0
        return
      }
      this.away = false
      // The page that a shortcut asked for, or the first one.
      if (!this.pages.length) this.pages.push({ build: this.root, at: 0, scroll: 0 })
      this.place()
      first = this.build()
    })
    menu.addEventListener('toggle', (event) => {
      const open = (event as ToggleEvent).newState === 'open'
      settings.ariaExpanded = String(open)
      if (open) {
        // A keyboard shortcut can already have focused another row before toggle runs.
        if (!menu.querySelector(':focus')) this.focus(first)
      } else this.leave()
      this.changed()
    })
    menu.addEventListener('keydown', (event) => this.key(event))
    menu.addEventListener('click', (event) => {
      if (event.target === menu) this.close()
    })
    this.follow()
  }

  /** Follow the window that the menu is in. */
  listen(page: Window, signal: AbortSignal) {
    const { view } = this
    const press = (event: Event) => {
      const path = event.composedPath()
      this.dismissed = this.open && !path.includes(view.menu)
      this.away = !path.includes(view.stage)
    }
    page.document.addEventListener('pointerdown', press, { capture: true, signal })
    const move = () => {
      if (this.open) this.place()
    }
    page.addEventListener('resize', move, { signal })
    page.addEventListener('scroll', move, { capture: true, passive: true, signal })
  }

  get open() {
    return this.view.menu.matches(':popover-open')
  }
  close() {
    if (!this.open) return
    this.view.menu.hidePopover()
    // Do not wait for the event. A dialog that opens now returns the focus to where it is.
    this.leave()
  }
  /** Open the menu at one of its pages. */
  show(page: () => Page, opener: HTMLElement) {
    this.close()
    this.pages.splice(0, Infinity, { build: page, at: 0, scroll: 0 })
    this.view.menu.showPopover()
    this.opener = opener
  }
  /** Show what changed meanwhile, such as the quality that plays now. */
  refresh() {
    if (!this.open) return
    const at = this.focused()
    const { scrollTop } = this.rows
    this.focus(this.build(at), scrollTop, at >= 0)
  }
  destroy() {
    this.close()
  }

  /** The row with the focus is gone, and browsers do not agree where it goes from there. */
  private leave() {
    const { menu, stage, settings } = this.view
    const { activeElement } = menu.getRootNode() as ShadowRoot
    const { ownerDocument: page } = stage
    const lost = page.activeElement === page.body || menu.contains(activeElement)
    if (lost && !this.away) (this.typed ? this.opener : stage).focus({ preventScroll: true })
    this.opener = settings
  }

  /** Beside its button where there is room, else at the edge of the screen. */
  private place() {
    const { menu, settings, stage } = this.view
    const { clientWidth: width, clientHeight: height } = stage.ownerDocument.documentElement
    const touch = stage.classList.contains('touch')
    const side = touch && height < 480 && width > height
    this.sheet = side || (touch && width < 620)
    menu.classList.toggle('sheet', this.sheet)
    menu.classList.toggle('side', side)
    const { style } = menu
    style.right = style.top = style.bottom = style.maxHeight = ''
    if (this.sheet) return
    const player = stage.getBoundingClientRect()
    // The button can be hidden in a narrow player.
    const box = settings.getClientRects()[0] ?? player
    const above = box.top - 16
    const below = height - box.bottom - 16
    const up = above > below || above > 380
    style.right = Math.max(8, width - Math.min(box.right, player.right - 8)) + 'px'
    if (up) style.bottom = height - box.top + 8 + 'px'
    else style.top = box.bottom + 8 + 'px'
    style.maxHeight = Math.max(160, Math.min(460, up ? above : below)) + 'px'
  }

  private items() {
    return [...this.panel.querySelectorAll<HTMLButtonElement>('button')]
  }
  /** The row with the focus, so that it can keep it. */
  private focused() {
    const { activeElement } = this.panel.getRootNode() as ShadowRoot
    return [...this.rows.querySelectorAll('button')].indexOf(activeElement as HTMLButtonElement)
  }

  private build(at = -1) {
    const { title, rows } = this.pages.at(-1)!.build()
    this.panel.ariaLabel = title
    this.rows = h('div', { class: 'rows', role: 'none' })
    for (const row of rows) {
      if (row.apart) this.rows.append(h('hr', { 'aria-hidden': 'true' }))
      this.rows.append(row.step ? this.stepper(row) : this.item(row))
    }
    const nested = this.pages.length > 1
    this.panel.replaceChildren(
      ...(nested || this.sheet ? [this.header(title, nested)] : []),
      this.rows,
    )
    const list = [...this.rows.querySelectorAll('button')]
    const checked = list.find(
      (button) => button.role === 'menuitemradio' && button.ariaChecked === 'true',
    )
    return (at < 0 ? checked : list[at]) ?? list[0]
  }

  private header(title: string, nested: boolean) {
    const words = this.words()
    const action = (name: string, symbol: IconName, run: () => void) => {
      const button = h('button', {
        type: 'button',
        role: 'menuitem',
        tabindex: '-1',
        'aria-label': name,
      })
      button.append(icon(symbol))
      button.addEventListener('click', run)
      return button
    }
    const bar = h('header', { role: 'none' })
    if (nested) bar.append(action(words.say('back') + ': ' + title, 'left', () => this.back()))
    bar.append(h('strong', { 'aria-hidden': 'true' }, title))
    if (this.sheet) bar.append(action(words.say('close'), 'close', () => this.close()))
    if (!nested) bar.classList.add('first')
    return bar
  }

  private item(row: Row) {
    const button = h('button', { class: 'item', type: 'button', tabindex: '-1', role: role(row) })
    if (row.checked !== undefined) button.ariaChecked = String(row.checked)
    if (row.items) button.ariaHasPopup = 'menu'
    const radio = role(row) === 'menuitemradio'
    if (radio) {
      const mark = icon('check')
      mark.classList.add('check')
      button.append(mark)
    } else if (row.icon) button.append(row.icon())
    else if (row.symbol) button.append(icon(row.symbol))
    button.append(h('span', { dir: 'auto' }, row.label))
    if (row.value) button.append(h('small', { dir: 'auto' }, row.value))
    if (row.toggle) button.append(h('i', { class: 'switch' }))
    if (row.items) button.append(icon('right'))
    button.addEventListener('click', () => {
      if (row.items) {
        Object.assign(this.pages.at(-1)!, { at: this.focused(), scroll: this.rows.scrollTop })
        const { label, items } = row
        this.pages.push({ build: () => ({ title: label, rows: items() }), at: -1, scroll: 0 })
        return this.focus(this.build())
      }
      // A dialog returns the focus to what had it, so close the menu first.
      if (!row.toggle) this.close()
      row.run?.()
      if (row.toggle) this.refresh()
    })
    return button
  }

  /** A value between two buttons that change it. */
  private stepper(row: Row) {
    const value = h('output', { 'aria-hidden': 'true' }, row.value ?? '')
    const side = (direction: -1 | 1) => {
      const sign = direction < 0 ? '−' : '+'
      const button = h('button', { type: 'button', role: 'menuitem', tabindex: '-1' }, sign)
      button.ariaLabel = [row.label, sign, row.value].filter(Boolean).join(' ')
      button.addEventListener('click', () => {
        row.step!(direction)
        this.refresh()
      })
      return button
    }
    const line = h('div', { class: 'stepper', role: 'none' })
    if (row.symbol) line.append(icon(row.symbol))
    line.append(h('span', { 'aria-hidden': 'true' }, row.label), side(-1), value, side(1))
    return line
  }

  private back() {
    if (this.pages.length < 2) return
    this.pages.pop()
    const { at, scroll } = this.pages.at(-1)!
    this.focus(this.build(at), scroll)
  }

  private focus(target?: HTMLElement, scroll = 0, move = true) {
    this.rows.scrollTop = scroll
    if (!target) return
    if (move) target.focus({ preventScroll: true })
    // Reveal the choice without moving the page behind the menu.
    const area = this.rows.getBoundingClientRect()
    const box = target.getBoundingClientRect()
    if (box.top < area.top) this.rows.scrollTop += box.top - area.top - 6
    else if (box.bottom > area.bottom) this.rows.scrollTop += box.bottom - area.bottom + 6
  }

  private key(event: KeyboardEvent) {
    // WebKit keeps the focus in here for a moment after the menu closes.
    if (!this.open || event.ctrlKey || event.metaKey || event.altKey) return
    const all = this.items()
    const { activeElement } = this.panel.getRootNode() as ShadowRoot
    const at = all.indexOf(activeElement as HTMLButtonElement)
    const rtl = this.view.stage.dir === 'rtl'
    const { key } = event
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: all.length - 1 }[key]
    if (to !== undefined) all[(to + all.length) % all.length]?.focus()
    else if (key === (rtl ? 'ArrowLeft' : 'ArrowRight') && all[at]?.ariaHasPopup) all[at].click()
    else if (key === (rtl ? 'ArrowRight' : 'ArrowLeft') || key === 'Backspace') this.back()
    else if (key === 'Tab') this.close()
    else if (/^\S$/.test(key)) {
      const letter = key.toLowerCase()
      const others = [...all.slice(at + 1), ...all.slice(0, at + 1)]
      others.find((one) => one.textContent.trim().toLowerCase().startsWith(letter))?.focus()
    } else return
    event.preventDefault()
    event.stopPropagation()
  }

  /** A sheet follows the finger that pulls it down by its header. */
  private follow() {
    const { panel } = this
    let from: number | undefined
    let begun = 0
    const settle = (event: PointerEvent, chosen: boolean) => {
      if (from === undefined) return
      const down = event.clientY - from
      const quick = down > 24 && performance.now() - begun < 250
      from = undefined
      panel.style.transition = panel.style.translate = ''
      if (chosen && (quick || down > 90)) this.close()
    }
    panel.addEventListener('pointerdown', (event) => {
      const { target } = event
      const upright = this.sheet && !this.view.menu.classList.contains('side')
      if (!upright || !(target instanceof Element) || !target.closest('header')) return
      if (target.closest('button')) return
      from = event.clientY
      begun = performance.now()
      panel.setPointerCapture(event.pointerId)
      panel.style.transition = 'none'
    })
    panel.addEventListener('pointermove', (event) => {
      if (from !== undefined) panel.style.translate = `0 ${Math.max(0, event.clientY - from)}px`
    })
    panel.addEventListener('pointerup', (event) => settle(event, true))
    panel.addEventListener('pointercancel', (event) => settle(event, false))
  }
}
