// The benchmark page. The choice of a setup is plain CSS. This keeps the reader's place
// when it changes, follows links to one setup, and steps through the files of the format test.
const wrapper = document.querySelector('.setups')
const bar = wrapper.querySelector('.setup')
const setups = [...wrapper.querySelectorAll('input')]
let chosen = setups.find((input) => input.checked)

/** Show a setup. What the reader looks at stays where it is. */
function choose(next) {
  chosen.checked = true
  const middle = innerHeight / 2
  const held = [...wrapper.querySelectorAll('.chapter')].find(
    (section) => section.getBoundingClientRect().bottom > middle,
  )
  const before = held?.getBoundingClientRect().top
  next.checked = true
  chosen = next
  if (held) scrollBy({ top: held.getBoundingClientRect().top - before, behavior: 'instant' })
}
for (const input of setups) input.addEventListener('change', () => choose(input))

/** A link can name a setup, such as #memory-web-hls. */
function follow() {
  const target = document.getElementById(location.hash.slice(1))
  const setup = setups.find((input) => input.value === target?.dataset.setup)
  if (!setup) return
  choose(setup)
  // Stop at the heading, below the bar. As a margin, so that the browser agrees.
  const head = target.closest('.chapter').querySelector('.chapter-head')
  const above = target.getBoundingClientRect().top - head.getBoundingClientRect().top
  target.style.scrollMarginTop = `${above + bar.offsetHeight}px`
  target.scrollIntoView({ behavior: 'instant' })
}
addEventListener('hashchange', follow)
// The same link again changes no address.
document.addEventListener('click', (event) => {
  const link = event.target.closest?.('a[href^="#"]')
  if (link && link.hash === location.hash) setTimeout(follow)
})
follow()

const played = document.querySelector('.played')
const files = JSON.parse(played.dataset.files)
const cursor = played.querySelector('.cursor')
const scrub = played.querySelector('.scrub')
const slider = scrub.querySelector('input')
const file = document.querySelector('.file')
const [title, outcome] = file.children

function show(index) {
  const [name, text] = files[index]
  cursor.style.setProperty('--file', index)
  title.textContent = name
  outcome.textContent = text
  slider.value = index + 1
  slider.ariaValueText = `${name}. ${text}`
}
slider.addEventListener('input', () => show(slider.value - 1))
played.addEventListener('pointermove', (event) => {
  const cells = event.pointerType === 'mouse' && event.target.closest('.cells')
  if (!cells) return
  const { left, width } = cells.getBoundingClientRect()
  const index = Math.floor(((event.clientX - left) / width) * files.length)
  if (index !== slider.value - 1) show(Math.min(files.length - 1, Math.max(0, index)))
})
cursor.hidden = scrub.hidden = file.hidden = false
show(slider.value - 1)
