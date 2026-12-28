// Shared behavior. Every page reads and works without it.
const header = document.querySelector('.site-header')
const edge = document.createElement('div')
edge.style.cssText = 'position:absolute;top:0;height:1px;width:1px'
document.body.prepend(edge)
new IntersectionObserver(([entry]) =>
  header.classList.toggle('stuck', !entry.isIntersecting),
).observe(edge)

// The menu on a phone closes when the keyboard leaves it for the page behind.
const menu = document.querySelector('#site-menu')
menu?.addEventListener('focusout', ({ relatedTarget: to }) => {
  if (to && !menu.contains(to) && !to.matches('.menu-button') && menu.matches(':popover-open'))
    menu.hidePopover()
})

// One takes a sample, the other the text of the whole page.
const copies = document.querySelectorAll('.copy, .copy-page')
// A screen reader hears what the button shows for a moment.
const said = document.createElement('p')
said.className = 'visually-hidden'
said.role = 'status'
if (copies.length) document.body.append(said)
const pageText = async () => {
  const response = await fetch('index.md')
  if (!response.ok) throw new Error('The page has no text')
  return new Blob([await response.text()], { type: 'text/plain' })
}
for (const button of copies) {
  const name = button.textContent
  button.hidden = false
  button.addEventListener('click', async () => {
    const source = button.closest('.code')?.querySelector('code')
    try {
      // Safari takes text that is still on its way only as a promise.
      if (source) await navigator.clipboard.writeText(source.textContent)
      else await navigator.clipboard.write([new ClipboardItem({ 'text/plain': pageText() })])
      button.textContent = 'Copied'
    } catch {
      if (!source) return location.assign('index.md')
      const key = /Mac|iPhone|iPad/.test(navigator.platform) ? '⌘C' : 'Ctrl+C'
      button.textContent = `Press ${key} to copy`
      getSelection().selectAllChildren(source)
    }
    said.textContent = button.textContent
    setTimeout(() => (button.textContent = name), 2000)
  })
}

// Tabs over panels that are all in the page. Without scripts they stack.
for (const group of document.querySelectorAll('[data-tabs]')) {
  const tabs = [...group.querySelectorAll('[role=tab]')]
  const show = (tab, focus) => {
    for (const one of tabs) {
      const on = one === tab
      one.ariaSelected = String(on)
      one.tabIndex = on ? 0 : -1
      document.getElementById(one.getAttribute('aria-controls')).hidden = !on
    }
    if (focus) tab.focus()
  }
  group.querySelector('[role=tablist]').hidden = false
  for (const tab of tabs) tab.addEventListener('click', () => show(tab))
  group.addEventListener('keydown', (event) => {
    const at = tabs.indexOf(event.target)
    if (at < 0) return
    const next = { ArrowRight: at + 1, ArrowLeft: at - 1, Home: 0, End: tabs.length - 1 }[event.key]
    if (next === undefined) return
    event.preventDefault()
    show(tabs.at(next % tabs.length), true)
  })
  show(tabs[0])
}

// Charts run once, when most of one is in view. See styles/motion.css.
const charts = [...document.querySelectorAll('.bars, .dots, .mac-dial svg')]
if (charts.length && !matchMedia('(prefers-reduced-motion: reduce)').matches) {
  document.documentElement.classList.add('moves')
  const start = new IntersectionObserver(
    (entries) => {
      for (const { target, intersectionRatio, intersectionRect } of entries) {
        if (intersectionRatio < 0.75 && intersectionRect.height < innerHeight / 2) continue
        target.parentElement.classList.add('running')
        start.unobserve(target)
      }
    },
    { threshold: [0.25, 0.5, 0.75] },
  )
  for (const chart of charts) start.observe(chart)
  for (const again of document.querySelectorAll('.race-key')) {
    const chart = again.previousElementSibling
    again.hidden = false
    again.querySelector('button').addEventListener('click', () => {
      const all = charts.filter((one) => chart.contains(one)).map((one) => one.parentElement)
      for (const one of all) one.classList.remove('running')
      void chart.offsetWidth // Start over, not from where they are.
      for (const one of all) one.classList.add('running')
    })
  }
}

// The page goes dark for the video, but only while the player is in view.
const theater = document.querySelector('xvp-player')
if (theater)
  new IntersectionObserver(
    ([entry]) => document.documentElement.classList.toggle('watching', entry.isIntersecting),
    { threshold: 0.5 },
  ).observe(theater)

// A name in a list becomes the title of the page it leads to, and goes back again.
const row = (address) =>
  document.querySelector(`main a[href="${new URL(address).pathname}"] > strong`)
const hand = (event, element) => {
  if (!event.viewTransition || !element) return
  element.style.viewTransitionName = 'title'
  // A browser may skip the change, for example when the next click comes early.
  const done = () => (element.style.viewTransitionName = '')
  event.viewTransition.ready.catch(() => {})
  event.viewTransition.finished.then(done, done)
}
addEventListener('pageswap', (event) => {
  const to = event.activation?.entry?.url
  if (!to) return
  const back = location.pathname.startsWith(new URL(to).pathname)
  const element = row(to) ?? (back && document.querySelector('h1'))
  sessionStorage.title = element?.textContent ?? ''
  hand(event, element)
})
addEventListener('pagereveal', (event) => {
  const from = window.navigation?.activation?.from?.url
  if (!from) return
  const same = [...document.querySelectorAll('h1')].find(
    (one) => one.textContent === sessionStorage.title,
  )
  hand(event, same ?? row(from))
})
