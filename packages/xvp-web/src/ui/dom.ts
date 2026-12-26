import { icons, type IconName } from './icons'

type Attributes = Record<string, string | boolean | undefined>

/** Make an element with its attributes and children. Nothing is parsed as HTML, so that
 * a page that demands trusted types can have the player too. */
export function h<K extends keyof HTMLElementTagNameMap>(
  name: K,
  attributes: Attributes = {},
  ...children: (Node | string)[]
): HTMLElementTagNameMap[K] {
  const element = document.createElement(name)
  for (const [key, value] of Object.entries(attributes))
    if (value !== undefined && value !== false)
      element.setAttribute(key, value === true ? '' : value)
  element.append(...children)
  return element
}

const SVG = 'http://www.w3.org/2000/svg'

export function icon(name: IconName) {
  const svg = document.createElementNS(SVG, 'svg')
  svg.setAttribute('viewBox', '0 0 24 24')
  svg.setAttribute('aria-hidden', 'true')
  svg.setAttribute('class', name)
  for (const shape of icons[name]) {
    const path = document.createElementNS(SVG, 'path')
    const filled = shape.startsWith('.')
    path.setAttribute('d', filled ? shape.slice(1) : shape)
    if (filled) path.setAttribute('class', 'solid')
    svg.append(path)
  }
  return svg
}

/** Show one of the icons of a button, and name what a press does. */
export function face(button: HTMLElement, name: IconName, label: string) {
  if (button.dataset.face !== name) {
    button.dataset.face = name
    for (const drawn of button.querySelectorAll('svg'))
      drawn.toggleAttribute('hidden', !drawn.classList.contains(name))
  }
  if (button.ariaLabel !== label) button.ariaLabel = label
}

/** Change a text or a state only when it differs, which saves the browser a layout. */
export function write(node: Element, text: string) {
  if (node.textContent !== text) node.textContent = text
}
export function hide(node: HTMLElement, hidden: boolean) {
  if (node.hidden !== hidden) node.hidden = hidden
}

/** Whether a file was offered by its address, and not as data. */
export const address = (value: unknown): value is string | URL =>
  typeof value === 'string' || value instanceof URL
