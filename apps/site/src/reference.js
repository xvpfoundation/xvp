// Search in the API reference, and the contents on a small screen.
// Without this every page still lists and links everything.
const form = document.querySelector('.find')
const input = form.querySelector('input')
const found = document.querySelector('.found')
const base = form.dataset.index.replace('symbols.json', '')
let symbols

const load = () => (symbols ??= fetch(form.dataset.index).then((answer) => answer.json()))

/** Exact names first, then names that start with the words, then the rest. The short ones first. */
function rank([name], words) {
  const last = name.toLowerCase().split('.').at(-1).split('(')[0]
  const text = words.join('')
  return (
    (last === text ? 0 : last.startsWith(text) ? 1 : last.includes(text) ? 2 : 3) * 1000 +
    name.length
  )
}

async function find() {
  const words = input.value
    .toLowerCase()
    .split(/[\s.]+/)
    .filter(Boolean)
  found.hidden = !words.length
  if (!words.length) return found.replaceChildren()
  const list = await load().catch(() => undefined)
  if (!list) {
    symbols = undefined
    found.textContent = 'The search could not load. Try again.'
    return
  }
  // The answer may come after more letters.
  const now = input.value
    .toLowerCase()
    .split(/[\s.]+/)
    .filter(Boolean)
  if (now.join() !== words.join()) return
  const hits = list
    .filter(([name]) => words.every((word) => name.toLowerCase().includes(word)))
    .sort((a, b) => rank(a, words) - rank(b, words))
  const rows = document.createElement('ul')
  rows.className = 'symbols'
  for (const [name, address, text] of hits.slice(0, 30)) {
    const row = document.createElement('li')
    const link = document.createElement('a')
    const code = document.createElement('code')
    code.textContent = name
    link.href = base + address
    link.append(code)
    row.append(link)
    if (text) row.append(Object.assign(document.createElement('p'), { textContent: text }))
    rows.append(row)
  }
  const count = document.createElement('p')
  count.className = 'count'
  count.textContent = !hits.length
    ? `Nothing is called “${input.value.trim()}”.`
    : hits.length > 30
      ? `The first 30 of ${hits.length}`
      : `${hits.length} found`
  found.replaceChildren(count, rows)
}

form.hidden = false
input.addEventListener('focus', () => load().catch(() => (symbols = undefined)), { once: true })
input.addEventListener('input', find)
form.addEventListener('submit', (event) => {
  event.preventDefault()
  found.querySelector('a')?.click()
})
// Back from a result, the browser fills in the words again.
addEventListener('pageshow', () => input.value && find())

// The contents show the open page.
const side = document.querySelector('aside .contents')
const open = side.querySelector('ul [aria-current]')
if (open) side.scrollTop = open.offsetTop - side.clientHeight / 2

const fold = document.querySelector('.contents-fold')
const close = () => (fold.open = false)
document.addEventListener('pointerdown', ({ target }) => fold.contains(target) || close())
document.addEventListener('keydown', ({ key }) => {
  if (key !== 'Escape' || !fold.open) return
  close()
  fold.querySelector('summary').focus()
})
