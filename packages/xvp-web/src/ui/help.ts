import { h, icon } from './dom'
import { shortcuts } from './keys'
import type { View } from './view'
import type { InterfaceWord, Words } from './words'

/** List what the keys do. */
export function explain({ shortcuts: dialog }: View, words: Words) {
  const { transport } = words
  const named: Record<string, string> = {
    mute: transport.mute,
    fullscreen: transport.enterFullscreen,
    pip: transport.enterPip,
  }
  const close = h('button', { type: 'button', part: 'button', 'aria-label': words.say('close') })
  close.append(icon('close'))
  close.addEventListener('click', () => dialog.close())
  const rows = shortcuts.map(([word, ...keys]) =>
    h(
      'div',
      {},
      h('dt', {}, named[word] ?? words.say(word as InterfaceWord)),
      h('dd', {}, ...keys.map((key) => h('kbd', {}, key === 'Space' ? words.say('space') : key))),
    ),
  )
  const title = h('h2', { id: 'shortcuts-title' }, words.say('shortcuts'))
  dialog.setAttribute('aria-labelledby', 'shortcuts-title')
  dialog.replaceChildren(h('header', {}, title, close), h('dl', {}, ...rows))
  // A press beside the list closes it.
  dialog.onclick = (event) => {
    if (event.target === dialog) dialog.close()
  }
  dialog.showModal()
}
