// Runs in a page after a key press. Finds controls whose focus ring stands beside another line.
export function doubled() {
  const found = new Map()
  const clear = (color) => /^rgba\(.*, 0\)$|^transparent$|\/ 0\)$/.test(color)
  const framed = (style) =>
    ['Top', 'Right', 'Bottom', 'Left'].every(
      (side) =>
        parseFloat(style[`border${side}Width`]) &&
        style[`border${side}Style`] !== 'none' &&
        !clear(style[`border${side}Color`]),
    )
  const ringed = (style) => style.outlineStyle !== 'none' && parseFloat(style.outlineWidth) > 0
  const all = []
  const collect = (root) => {
    for (const el of root.querySelectorAll('*')) {
      if (el.shadowRoot) collect(el.shadowRoot)
      if (
        el.matches('a[href], button, input, select, textarea, summary, [tabindex="0"]') &&
        !el.disabled &&
        el.checkVisibility() &&
        el.offsetWidth
      )
        all.push(el)
    }
  }
  collect(document)
  for (const el of all) {
    el.focus()
    if (!el.matches(':focus-visible')) continue
    const own = getComputedStyle(el)
    const box = el.getBoundingClientRect()
    const lines = []
    // An input that nobody sees lies over something that shows its focus.
    if (ringed(own) && own.opacity !== '0') lines.push('ring')
    // A border counts unless the ring lies on it or has its color.
    const covered = (style) =>
      ringed(style) &&
      parseFloat(style.outlineOffset) < 0 &&
      -parseFloat(style.outlineOffset) <= parseFloat(style.outlineWidth) &&
      -parseFloat(style.outlineOffset) >= parseFloat(style.borderTopWidth)
    if (
      own.opacity !== '0' &&
      framed(own) &&
      !covered(own) &&
      own.borderTopColor !== own.outlineColor
    )
      lines.push('own border')
    for (let up = el.parentElement, deep = 0; up && deep < 4; up = up.parentElement, deep++) {
      const style = getComputedStyle(up)
      const around = up.getBoundingClientRect()
      const near = [
        box.left - around.left,
        around.right - box.right,
        box.top - around.top,
        around.bottom - box.bottom,
      ].filter((gap) => gap >= -1 && gap < 7).length
      if (ringed(style)) lines.push('ring of ' + (up.className || up.id || up.localName))
      if (
        near >= 3 &&
        framed(style) &&
        !covered(style) &&
        style.borderTopColor !== own.outlineColor
      )
        lines.push('border of ' + (up.className || up.id || up.localName))
    }
    if (lines.length > 1) {
      const name =
        el.localName +
        (el.id ? '#' + el.id : '') +
        '.' +
        String(el.className?.baseVal ?? el.className).replaceAll(' ', '.')
      found.set(
        name +
          (el.id || el.className ? '' : '@' + (el.closest('[id]')?.id ?? '')) +
          ' | ' +
          lines.join(' + '),
        (el.ariaLabel ?? el.textContent ?? '').trim().slice(0, 30),
      )
    }
  }
  return [...found].map(([what, name]) => `${what} (${name})`)
}
