// An empty window that plays the files you drop on it. The player loads while people reach
// for a file, so the page itself is there at once.
import type { PlayerItem, PlayerText, XvpPlayerElement } from 'xvp-web/player'
import { accept, dropped, inOrder, sort, subtitlesOf } from './files'

const page = document.documentElement.classList
const element = <T extends HTMLElement>(id: string) => document.getElementById(id) as T
const player = element<XvpPlayerElement>('player')
const picker = element<HTMLInputElement>('file')
picker.accept = accept.join()

const loaded = import('xvp-web/player')
// The engine is larger than the controls. Whoever opens a file hears about a failure.
loaded.then(() => player.ready).catch(() => {})

let files: (PlayerItem & { source: File })[] = []
/** The file that plays, by its place in the list. */
let at = 0

function browse() {
  // Safari allows sound only within a press, and choosing a file takes a while.
  if (!files.length) player.play?.()
  picker.click()
}
function say(text: string) {
  if (files.length) player.showMessage(text)
  else element('hint').textContent = text
}

async function open(chosen: File[]) {
  const { media, subtitles } = sort(chosen)
  if (!media.length && subtitles.length && files.length) return add(subtitles)
  if (!media.length)
    return say(
      subtitles.length
        ? 'These are subtitles. Open them together with their video.'
        : 'There is nothing to play in there.',
    )
  try {
    await loaded
  } catch {
    return say('XVP could not start. Check the connection and load this page again.')
  }
  // Thousands of files are a whole disk that somebody dropped.
  files = media.slice(0, 2000).map((source) => ({ source }))
  offer(subtitles)
  page.add('playing')
  player.hidden = false
  for (const color of document.querySelectorAll<HTMLMetaElement>('[name=theme-color]'))
    color.content = '#000000'
  player.open(files)
  player.play()
}

/** Subtitles go to the files with their names. A single file gets all of them. */
function offer(texts: File[]) {
  for (const file of files) {
    const own = subtitlesOf(file.source, texts, files.length === 1)
    file.subtitles = [
      ...(file.subtitles ?? []),
      ...own.map((source, i): PlayerText => ({ source, label: source.name, default: !i })),
    ]
  }
}
/** Subtitles that come later show at once. */
function add(texts: File[]) {
  offer(texts)
  const [match = texts[0]!] = subtitlesOf(files[at]!.source, texts, files.length === 1)
  player.addSubtitles({ source: match, label: match.name })
}

player.labels = { retry: 'Choose another file' }
player.addEventListener('retry', (event) => {
  event.preventDefault()
  browse()
})
player.addEventListener('titlechange', ({ detail }) => {
  at = detail.index
  document.title = detail.title + ' · XVP'
})
element('choose').onclick = element('open').onclick = browse
addEventListener('keydown', ({ code, ctrlKey, metaKey, altKey, repeat }) => {
  if (code === 'KeyO' && files.length && !(ctrlKey || metaKey || altKey || repeat)) browse()
})
// Where a page has no fullscreen, the player has the whole window already.
page.toggle('small', !document.fullscreenEnabled)
picker.onchange = () => {
  // The list empties with the field, which has to notice the same file twice.
  const chosen = inOrder(picker.files!)
  picker.value = ''
  if (chosen.length) void open(chosen)
}

// Only files can be dropped. Anything else would make the browser leave the page.
let quiet = 0
addEventListener('dragover', (event) => {
  event.preventDefault()
  const some = event.dataTransfer!.types.includes('Files')
  event.dataTransfer!.dropEffect = some ? 'copy' : 'none'
  page.toggle('dragging', some)
  // A drag that leaves in a hurry can end without a word.
  clearTimeout(quiet)
  quiet = window.setTimeout(() => page.remove('dragging'), 1000)
})
// The gate lies over everything during a drag, so leaving it is leaving the window.
element('gate').ondragleave = () => page.remove('dragging')
addEventListener('drop', (event) => {
  event.preventDefault()
  page.remove('dragging')
  dropped(event.dataTransfer!).then(open, () =>
    say('The browser cannot read this. Choose the files instead.'),
  )
})
