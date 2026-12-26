// Mark the section on screen in the contents, and lead to the same section in
// the guides of the other SDKs. Without this the contents are plain links.
const sections = [...document.querySelectorAll('.steps > section')]
const links = [...document.querySelectorAll('.contents a[href^="#"]')]
const others = [...document.querySelectorAll('.sdk-switch a:not([aria-current])')]
const side = document.querySelector('aside .contents')
const fold = document.querySelector('.contents-fold')
const now = fold.querySelector('.now')
let current = ''
let held

function mark(id) {
  if (id === current) return
  current = id
  for (const link of links) {
    if (link.hash === '#' + id) link.setAttribute('aria-current', 'location')
    else link.removeAttribute('aria-current')
  }
  for (const link of others) link.hash = id
  now.textContent = links.find((link) => link.hash === '#' + id)?.textContent ?? ''

  // Contents that are taller than the window follow along.
  const own = side.querySelector('[aria-current=location]')
  if (!own || side.scrollHeight <= side.clientHeight) return
  const { top, bottom } = own.getBoundingClientRect()
  const frame = side.getBoundingClientRect()
  if (top < frame.top || bottom > frame.bottom)
    side.scrollTop += (top + bottom - frame.top - frame.bottom) / 2
}

// The current section crosses a line a third of the way down. Near the end of
// the page the line sinks to the bottom, so that the last ones get their turn.
function update() {
  if (held !== undefined && Math.abs(scrollY - held) < 48) return
  held = undefined
  const height = innerHeight
  const left = document.documentElement.scrollHeight - height - scrollY
  // The line moves down over the first screen and the last, so the first and last part get their turn.
  const line = (height * (2 + Math.min(1, scrollY / height) - 2 * Math.min(1, left / height))) / 3
  mark((sections.findLast((one) => one.getBoundingClientRect().top <= line) ?? sections[0]).id)
}

// A chosen section stays marked until the reader scrolls on.
function arrive() {
  const target = location.hash && document.getElementById(location.hash.slice(1))
  const section = target && target.closest('.steps > section')
  if (!section) return update()
  held = scrollY
  mark(section.id)
}

let waiting = false
addEventListener(
  'scroll',
  () => {
    if (waiting) return
    waiting = true
    requestAnimationFrame(() => {
      waiting = false
      update()
    })
  },
  { passive: true },
)
addEventListener('resize', update)
addEventListener('hashchange', arrive)
requestAnimationFrame(arrive)

// On a small screen the contents open over the text, and close when they are done.
const close = () => (fold.open = false)
fold.addEventListener('click', ({ target }) => target.closest('a') && close())
document.addEventListener('pointerdown', ({ target }) => fold.contains(target) || close())
document.addEventListener('keydown', ({ key }) => {
  if (key !== 'Escape' || !fold.open) return
  close()
  fold.querySelector('summary').focus()
})
