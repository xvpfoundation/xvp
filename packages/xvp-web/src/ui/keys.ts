/** What the keys do. A key whose button the page has hidden does nothing. */
export interface Commands {
  toggle(): void
  skip(seconds: number): void
  /** Go to a tenth of the video. */
  jump(tenth: number): void
  frame(direction: -1 | 1): void
  louder(by: number): void
  mute(): void
  faster(steps: -1 | 1): void
  captions(): void
  pip(): void
  fullscreen(): void
  /** Leave a filled page. Returns whether it was. */
  escape(): boolean
  title(direction: -1 | 1): void
  shortcuts(): void
}

/** Every shortcut, for the list that explains them. */
export const shortcuts = [
  ['playPause', 'Space', 'K'],
  ['skipFive', '←', '→'],
  ['skipTen', 'J', 'L'],
  ['jump', '0', '9'],
  ['frame', ',', '.'],
  ['slower', '<', '>'],
  ['louder', '↑', '↓'],
  ['mute', 'M'],
  ['subtitles', 'C'],
  ['fullscreen', 'F'],
  ['pip', 'I'],
  ['otherTitle', 'P', 'N'],
  ['thisList', '?'],
] as const

/** Only these act again while they are held. */
const REPEATS = new Set(['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', 'j', 'l', ',', '.'])

const roles = (...names: string[]) => names.map((name) => `[role=${name}]`).join()
/** Elements that Space presses. */
const PRESSED =
  'button, summary, input:is([type=button], [type=checkbox], [type=color], [type=file], [type=image], [type=reset], [type=submit]),' +
  roles('button', 'checkbox', 'switch')
/** Elements that also use letters or arrows. */
const BUSY =
  `input:not(${PRESSED}), textarea, select, option, audio[controls], video[controls],` +
  roles('textbox', 'searchbox', 'combobox', 'listbox', 'slider', 'spinbutton', 'scrollbar') +
  ',' +
  roles('menu', 'menubar', 'tablist', 'radiogroup', 'tree', 'grid', 'treegrid', 'application')

/** Whether the key belongs to an element that has the focus, or to one around it. */
function taken(event: KeyboardEvent, key: string) {
  return event.composedPath().some((node) => {
    // Each window has an `HTMLElement` of its own, and the player can move between them.
    const element = node as HTMLElement
    if (element.nodeType !== Node.ELEMENT_NODE) return false
    if (element.isContentEditable || element.matches(BUSY)) return true
    return key === ' ' && element.matches(PRESSED)
  })
}

/** Act on a key. Returns whether it was one of the player's. */
export function press(event: KeyboardEvent, act: Commands, slider?: 'seek' | 'volume') {
  if (event.defaultPrevented || event.ctrlKey || event.metaKey || event.altKey) return false
  // Digits go by their place, because AZERTY types them only with Shift.
  const digit = event.shiftKey ? undefined : /^(?:Digit|Numpad)(\d)$/.exec(event.code)?.[1]
  // A Latin letter or a sign is what it types. Letters of other scripts go by their place.
  const letter = /^[!-~\p{Script=Latin}]$/u.test(event.key)
    ? event.key
    : /^Key(\w)$/.exec(event.code)?.[1]
  let key = digit ?? letter?.toLowerCase() ?? event.key
  // On a slider every arrow moves that slider.
  if (slider === 'seek') key = { ArrowUp: 'ArrowRight', ArrowDown: 'ArrowLeft' }[key] ?? key
  if (slider === 'volume') key = { ArrowRight: 'ArrowUp', ArrowLeft: 'ArrowDown' }[key] ?? key
  if (!slider && taken(event, key)) return false
  const commands: Record<string, () => void> = {
    ' ': () => act.toggle(),
    k: () => act.toggle(),
    j: () => act.skip(-10),
    l: () => act.skip(10),
    ArrowLeft: () => act.skip(-5),
    ArrowRight: () => act.skip(5),
    ArrowUp: () => act.louder(0.05),
    ArrowDown: () => act.louder(-0.05),
    ',': () => act.frame(-1),
    '.': () => act.frame(1),
    '<': () => act.faster(-1),
    '>': () => act.faster(1),
    m: () => act.mute(),
    c: () => act.captions(),
    f: () => act.fullscreen(),
    i: () => act.pip(),
    n: () => act.title(1),
    p: () => act.title(-1),
    '?': () => act.shortcuts(),
  }
  if (key === 'Escape') {
    if (!act.escape()) return false
  } else if (/^\d$/.test(key)) act.jump(Number(key))
  else {
    const command = Object.hasOwn(commands, key) ? commands[key] : undefined
    if (!command) return false
    if (!event.repeat || REPEATS.has(key)) command()
  }
  event.preventDefault()
  return true
}
